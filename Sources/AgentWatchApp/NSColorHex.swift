import AppKit

extension NSColor {
    /// `#RRGGBB`, or nothing when the colour cannot be resolved into one.
    ///
    /// The conversion is not optional politeness: a system colour is a catalog colour with no
    /// components of its own, and asking one for `redComponent` raises rather than returns.
    var srgbHex: String? {
        guard let color = usingColorSpace(.sRGB) else {
            return nil
        }
        let channel = { (value: CGFloat) in Int((value * 255).rounded()) }
        return String(
            format: "#%02X%02X%02X",
            channel(color.redComponent),
            channel(color.greenComponent),
            channel(color.blueComponent)
        )
    }

    /// `#RRGGBB`, with `AA` after it for a colour that is not opaque: for the marks a theme may
    /// draw translucent, such as secondary text on a dark background.
    var srgbHexWithAlpha: String? {
        guard let hex = srgbHex, let alpha = usingColorSpace(.sRGB)?.alphaComponent else {
            return nil
        }
        let byte = Int((alpha * 255).rounded())
        return byte == 255 ? hex : hex + String(format: "%02X", byte)
    }

    /// Reads `#RRGGBB` or `#RRGGBBAA`, as the core spells every colour it answers.
    convenience init?(hex: String) {
        let digits = hex.hasPrefix("#") ? String(hex.dropFirst()) : hex
        guard digits.count == 6 || digits.count == 8, digits.allSatisfy(\.isHexDigit),
            let value = Int(digits, radix: 16)
        else {
            return nil
        }
        let rgb = digits.count == 8 ? value >> 8 : value
        self.init(
            srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: digits.count == 8 ? CGFloat(value & 0xFF) / 255 : 1
        )
    }
}
