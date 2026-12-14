//! The notification-area icon: the sphere of Swift's `MenuBarSphereRenderer`, each state's colour a
//! soft patch on it, lit from above. The core decides the cells, their colours and each state's
//! share and place (`icon_cells`, `sphere_layout`); this module only paints, a pixel at a time,
//! with Swift's numbers. The icon stands still: the sway, the halo and the swell of macOS need a
//! moving picture, which a notification-area icon is not.

use agent_watch_core::SessionAttention;
use agent_watch_core::menu_icon::sphere_layout;
use agent_watch_core::theme_look::IconCell;

/// How far from the middle each state's colour is centred, as a share of the radius.
const ANCHOR_DISTANCE: f64 = 0.52;
/// How widely a colour spreads, as a share of the radius, for a state holding a quarter.
const SPREAD: f64 = 0.42;
const RIM_DARKENING: f64 = 0.16;
const BOTTOM_GLOW: f64 = 0.38;
const HIGHLIGHT_CENTRE: (f64, f64) = (-0.36, 0.44);
const HIGHLIGHT_RADIUS: f64 = 0.32;
const HIGHLIGHT_STRENGTH: f64 = 0.95;
/// The empty ring's line on macOS's sphere of 18 points.
const EMPTY_LINE: f64 = 1.5;
const MAC_DIAMETER: f64 = 18.0;

/// An icon `size` pixels square, as unpremultiplied RGBA bytes. `empty_ink` is the alpha of the
/// ring a sphere holding nothing is drawn as, white on a dark bar and black on a light one.
pub fn paint(cells: &[IconCell], size: u32, dark: bool, empty_ink: f64) -> Vec<[u8; 4]> {
    let held: Vec<&IconCell> = cells.iter().filter(|cell| cell.count > 0).collect();
    let pixels = (0..size).flat_map(|row| (0..size).map(move |column| (row, column)));
    let radius = f64::from(size) / 2.0;
    let unit = |row: u32, column: u32| {
        (
            (f64::from(column) + 0.5 - radius) / radius,
            (radius - (f64::from(row) + 0.5)) / radius,
        )
    };
    let Some(first) = held.first() else {
        let ink = if dark { 255 } else { 0 };
        let line = EMPTY_LINE * f64::from(size) / MAC_DIAMETER;
        let middle = radius - line / 2.0;
        return pixels
            .map(|(row, column)| {
                let (x, y) = unit(row, column);
                let from_line = ((x.hypot(y) * radius) - middle).abs();
                let coverage = (line / 2.0 - from_line + 0.5).clamp(0.0, 1.0);
                [ink, ink, ink, byte(empty_ink * coverage)]
            })
            .collect();
    };
    let counts: Vec<usize> = held.iter().map(|cell| cell.count).collect();
    let shares = sphere_layout(&counts, first.attention == SessionAttention::NeedsPerson);
    let palette: Vec<[f64; 3]> = held.iter().map(|cell| rgb(&cell.accent)).collect();
    let anchors: Vec<(f64, f64)> = shares
        .iter()
        .map(|share| {
            if shares.len() > 1 {
                let radians = share.angle.to_radians();
                (
                    ANCHOR_DISTANCE * radians.sin(),
                    ANCHOR_DISTANCE * radians.cos(),
                )
            } else {
                (0.0, 0.0)
            }
        })
        .collect();
    let spreads: Vec<f64> = shares
        .iter()
        .map(|share| SPREAD * (share.share / 0.25).sqrt())
        .collect();
    pixels
        .map(|(row, column)| {
            let (x, y) = unit(row, column);
            let distance = x.hypot(y);
            let coverage = ((1.0 - distance) * radius + 0.5).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                return [0, 0, 0, 0];
            }
            let mut total = 0.0;
            let mut colour = [0.0; 3];
            for (index, share) in shares.iter().enumerate() {
                let dx = x - anchors[index].0;
                let dy = y - anchors[index].1;
                let spread = spreads[index];
                let weight = share.share * (-(dx * dx + dy * dy) / (2.0 * spread * spread)).exp();
                for channel in 0..3 {
                    colour[channel] += palette[index][channel] * weight;
                }
                total += weight;
            }
            let total = total.max(f64::MIN_POSITIVE);
            // The light over the colours, as Swift lays it: black at the rim, white haze at the
            // bottom, one highlight upper left.
            let rim = RIM_DARKENING * distance.powi(3);
            let glow = BOTTOM_GLOW * smoothstep(0.15, 1.0, -y) * smoothstep(0.3, 1.0, distance);
            let hx = (x - HIGHLIGHT_CENTRE.0) / HIGHLIGHT_RADIUS;
            let hy = (y - HIGHLIGHT_CENTRE.1) / (HIGHLIGHT_RADIUS * 0.7);
            let shine = HIGHLIGHT_STRENGTH * (-(hx * hx + hy * hy) * 1.6).exp();
            let white = shine + glow * (1.0 - shine);
            let alpha = shine + (glow + rim * (1.0 - glow)) * (1.0 - shine);
            let lit = |channel: usize| {
                let base = (colour[channel] / total).clamp(0.0, 1.0);
                byte(white.clamp(0.0, 1.0) + base * (1.0 - alpha.clamp(0.0, 1.0)))
            };
            [lit(0), lit(1), lit(2), byte(coverage)]
        })
        .collect()
}

fn smoothstep(lower: f64, upper: f64, value: f64) -> f64 {
    let t = ((value - lower) / (upper - lower)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `#RRGGBB` as fractions; anything else is grey, a colour the core never hands out.
fn rgb(hex: &str) -> [f64; 3] {
    let digits = hex.trim_start_matches('#');
    let channel = |at: usize| {
        digits
            .get(at..at + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .map_or(0.5, |value| f64::from(value) / 255.0)
    };
    [channel(0), channel(2), channel(4)]
}

fn byte(fraction: f64) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a byte's range first"
    )]
    let value = (fraction.clamp(0.0, 1.0) * 255.0).round() as u8;
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(attention: SessionAttention, count: usize, accent: &str) -> IconCell {
        IconCell {
            attention,
            count,
            accent: accent.to_owned(),
            breath_depth: 0.0,
            cycle: 1.0,
            fade_to: None,
        }
    }

    fn at(pixels: &[[u8; 4]], size: u32, row: u32, column: u32) -> [u8; 4] {
        pixels[usize::try_from(row * size + column).unwrap()]
    }

    /// Writes the icon for a few mixes of sessions, in the built-in theme's colours, as raw RGBA
    /// files of 64 pixels square into `AGENT_WATCH_SPHERE_DIR`, for a person to look at.
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn paints_pictures() {
        use agent_watch_core::session::SessionAttentionCounts;
        use agent_watch_core::theme::{MenuBarTiming, Theme};
        use agent_watch_core::theme_look::{PhaseCounts, icon_cells};
        let folder = std::path::PathBuf::from(std::env::var_os("AGENT_WATCH_SPHERE_DIR").unwrap());
        let mixes: [(&str, [usize; 4]); 4] = [
            ("empty", [0, 0, 0, 0]),
            ("working", [0, 2, 0, 0]),
            ("one-waits", [1, 2, 1, 3]),
            ("all-four", [2, 2, 2, 2]),
        ];
        for (name, counts) in mixes {
            let cells: Vec<IconCell> = icon_cells(
                SessionAttentionCounts::EMPTY,
                &SessionAttention::COUNTED,
                Theme::standard().look(true),
                &PhaseCounts::new(),
                &MenuBarTiming::default(),
            )
            .into_iter()
            .zip(counts)
            .map(|(cell, count)| IconCell { count, ..cell })
            .collect();
            let bytes: Vec<u8> = paint(&cells, 64, true, MenuBarTiming::default().empty_mark)
                .into_iter()
                .flatten()
                .collect();
            std::fs::write(folder.join(format!("{name}.rgba")), bytes).unwrap();
        }
    }

    #[test]
    fn a_sphere_holding_nothing_is_a_ring() {
        let cells = [cell(SessionAttention::Working, 0, "#00FF00")];
        let pixels = paint(&cells, 32, true, 0.4);
        assert_eq!(at(&pixels, 32, 16, 16)[3], 0, "the middle is empty");
        let edge = at(&pixels, 32, 16, 1);
        assert_eq!(edge[0], 255, "white ink on a dark bar");
        assert!(
            edge[3] > 0 && edge[3] <= 102,
            "the ring is the empty ink, {}",
            edge[3]
        );
        assert_eq!(at(&pixels, 32, 0, 0)[3], 0, "the corner is outside");
    }

    #[test]
    fn one_state_colours_the_whole_sphere() {
        let cells = [
            cell(SessionAttention::NeedsPerson, 0, "#FF8800"),
            cell(SessionAttention::Working, 3, "#0000FF"),
        ];
        let pixels = paint(&cells, 32, true, 0.4);
        // Below the middle, away from the highlight and the glow: the colour shows through.
        let middle = at(&pixels, 32, 18, 18);
        assert_eq!(middle[3], 255);
        assert!(
            middle[2] > 150 && middle[0] < 90 && middle[1] < 90,
            "{middle:?}"
        );
        assert_eq!(at(&pixels, 32, 0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn needs_you_holds_the_top() {
        let cells = [
            cell(SessionAttention::NeedsPerson, 1, "#FF0000"),
            cell(SessionAttention::Quiet, 11, "#0000FF"),
        ];
        let pixels = paint(&cells, 64, true, 0.4);
        // Twelve o'clock, inside the rim and right of the highlight, is red; six is blue.
        let top = at(&pixels, 64, 12, 40);
        let bottom = at(&pixels, 64, 52, 32);
        assert!(top[0] > top[2], "top {top:?}");
        assert!(bottom[2] > bottom[0], "bottom {bottom:?}");
    }
}
