//! A colour as Windows' Color dialog holds it: a `COLORREF`, red in the low byte, then green and
//! blue, `0x00BBGGRR` — the reverse of the `#RRGGBB` a theme writes. The rule is plain, so it is
//! here rather than in `system`, and its checks run on every system.

/// `#RRGGBB`'s three bytes as a `COLORREF`.
pub const fn colour_ref([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_le_bytes([red, green, blue, 0])
}

/// A `COLORREF`'s three bytes, red first; the high byte, which Windows leaves zero, is dropped.
pub const fn rgb_of(colour_ref: u32) -> [u8; 3] {
    let [red, green, blue, _] = colour_ref.to_le_bytes();
    [red, green, blue]
}

/// `#RRGGBB` in capitals, as a theme writes a colour.
pub fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_ref_holds_red_in_its_low_byte() {
        // Measured on Windows 10.0.22621: red 18, green 52, blue 86 typed into the dialog came
        // back as 0x563412.
        assert_eq!(colour_ref([18, 52, 86]), 0x0056_3412);
        assert_eq!(rgb_of(0x0056_3412), [18, 52, 86]);
        assert_eq!(rgb_of(0xFF56_3412), [18, 52, 86]);
        assert_eq!(hex(rgb_of(0x00EA_E0DC)), "#DCE0EA");
    }
}
