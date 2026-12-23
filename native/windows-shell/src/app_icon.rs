//! The app's own icon, `app.ico`: the notification area's sphere with one session that needs a
//! person, one at work and one done, in the built-in theme's colours. `build.rs` puts the file into
//! the executable, `window_attributes` gives it to the windows and `release.ps1` to the installer.
//! The file is drawn by the same code as the sphere; the test here holds it to that code.

use agent_watch_core::SessionAttention;
use agent_watch_core::session::SessionAttentionCounts;
use agent_watch_core::theme::{MenuBarTiming, Theme};
use agent_watch_core::theme_look::{IconCell, PhaseCounts, icon_cells};

/// The sizes Windows asks for, from a title bar at 100% to a large tile; the last two as PNG, as
/// Windows' own icons keep them.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const FIRST_PNG: u32 = 128;
const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/app.ico");

fn painted(size: u32) -> Vec<[u8; 4]> {
    let cells: Vec<IconCell> = icon_cells(
        SessionAttentionCounts::EMPTY,
        &SessionAttention::COUNTED,
        Theme::standard().look(true),
        &PhaseCounts::new(),
        &MenuBarTiming::default(),
    )
    .into_iter()
    .map(|cell| IconCell {
        count: usize::from(cell.attention != SessionAttention::Quiet),
        ..cell
    })
    .collect();
    crate::sphere::paint(&cells, size, true, 0.0)
}

fn png(size: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels.as_flattened()).unwrap();
    writer.finish().unwrap();
    bytes
}

/// A bitmap as an icon holds it: a header that counts the mask's rows too, the colours bottom row
/// first as BGRA, and a mask left empty, since the alpha says what is seen.
fn bitmap(size: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    let row = usize::try_from(size).unwrap();
    for line in pixels.chunks(row).rev() {
        for &[red, green, blue, alpha] in line {
            bytes.extend([blue, green, red, alpha]);
        }
    }
    bytes.resize(bytes.len() + row.div_ceil(32) * 4 * row, 0);
    bytes
}

fn icon() -> Vec<u8> {
    let images: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&size| {
            let pixels = painted(size);
            if size < FIRST_PNG {
                bitmap(size, &pixels)
            } else {
                png(size, &pixels)
            }
        })
        .collect();
    let count = u16::try_from(SIZES.len()).unwrap();
    let mut bytes: Vec<u8> = [0, 1, count].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut offset = 6 + 16 * SIZES.len();
    for (size, image) in SIZES.iter().zip(&images) {
        // A side of 256 is written as 0.
        let side = u8::try_from(*size).unwrap_or(0);
        bytes.extend([side, side, 0, 0, 1, 0, 32, 0]);
        bytes.extend(u32::try_from(image.len()).unwrap().to_le_bytes());
        bytes.extend(u32::try_from(offset).unwrap().to_le_bytes());
        offset += image.len();
    }
    bytes.extend(images.into_iter().flatten());
    bytes
}

fn number(bytes: &[u8], at: usize) -> usize {
    let bytes: [u8; 4] = bytes[at..at + 4].try_into().unwrap();
    usize::try_from(u32::from_le_bytes(bytes)).unwrap()
}

/// The images of an icon file, each as its size and its pixels as RGBA.
fn images(file: &[u8]) -> Vec<(u32, Vec<[u8; 4]>)> {
    let count = usize::from(u16::from_le_bytes([file[4], file[5]]));
    (0..count)
        .map(|index| {
            let entry = 6 + 16 * index;
            let size = match file[entry] {
                0 => 256,
                side => u32::from(side),
            };
            let start = number(file, entry + 12);
            let image = &file[start..start + number(file, entry + 8)];
            if !image.starts_with(b"\x89PNG") {
                let row = usize::try_from(size).unwrap();
                let pixels = image[40..40 + row * row * 4]
                    .chunks(row * 4)
                    .rev()
                    .flat_map(|line| line.chunks(4).map(|p| [p[2], p[1], p[0], p[3]]))
                    .collect();
                return (size, pixels);
            }
            let mut reader = png::Decoder::new(std::io::Cursor::new(image))
                .read_info()
                .unwrap();
            let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut bytes).unwrap();
            (size, bytes.as_chunks().0.to_vec())
        })
        .collect()
}

#[test]
fn the_icon_file_is_the_sphere_as_the_code_draws_it() {
    let file = images(&std::fs::read(FILE).unwrap());
    assert_eq!(
        file.iter().map(|(size, _)| *size).collect::<Vec<_>>(),
        SIZES
    );
    for (size, pixels) in file {
        assert!(
            pixels == painted(size),
            "app.ico at {size} is another picture: run `cargo test writes_the_icon -- --ignored`"
        );
    }
}

/// Draws `app.ico` anew after a change to the sphere or the built-in theme.
#[test]
#[ignore = "writes app.ico"]
fn writes_the_icon() {
    std::fs::write(FILE, icon()).unwrap();
}
