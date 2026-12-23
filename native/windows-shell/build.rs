//! Compiles the windows in `ui/` with the Fluent style, the one Slint picks for Windows, and puts
//! `app.ico` into the executable, where Explorer, the Start menu and the taskbar look for it.

use std::path::Path;

const ICON: &str = "app.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    if let Err(error) = slint_build::compile_with_config("ui/widget.slint", config) {
        panic!("ui/widget.slint: {error}");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    let icon = std::fs::read(ICON).unwrap_or_else(|error| panic!("{ICON}: {error}"));
    let folder = std::env::var_os("OUT_DIR").expect("Cargo names the folder for what is built");
    let file = Path::new(&folder).join("app.res");
    std::fs::write(&file, resources(&icon)).unwrap_or_else(|error| panic!("app.res: {error}"));
    println!("cargo:rustc-link-arg-bins={}", file.display());
}

/// The icon file as a compiled resource script, which the linker takes as it is: one resource per
/// picture, numbered from 1, and the group that lists them, numbered 1. Written here because the
/// resource compiler comes with the Windows SDK, whose place differs from machine to machine.
fn resources(icon: &[u8]) -> Vec<u8> {
    let count = u16::from_le_bytes([icon[4], icon[5]]);
    let mut file = resource(0, 0, &[]);
    let mut group = icon[..6].to_vec();
    for index in 0..count {
        let entry = &icon[6 + 16 * usize::from(index)..][..16];
        let number = |at: usize| {
            u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]) as usize
        };
        file.extend(resource(
            RT_ICON,
            index + 1,
            &icon[number(12)..][..number(8)],
        ));
        // The group's entry ends with the picture's number where the file's has its place.
        group.extend(&entry[..12]);
        group.extend((index + 1).to_le_bytes());
    }
    file.extend(resource(RT_GROUP_ICON, 1, &group));
    file
}

/// One entry of a `.res` file: its header of 32 bytes, then the data up to a multiple of four.
fn resource(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).expect("an icon is far below 4 GB");
    let mut bytes = Vec::new();
    bytes.extend(length.to_le_bytes());
    bytes.extend(32_u32.to_le_bytes());
    for number in [0xFFFF, kind, 0xFFFF, name] {
        bytes.extend(number.to_le_bytes());
    }
    // The data's version, the memory flags and the language, all neutral, then two versions.
    bytes.extend([0; 16]);
    bytes.extend(data);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}
