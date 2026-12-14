//! A size in bytes as Swift's `ByteCountFormatter` says it with `countStyle: .file`, the words
//! the Working Copies page shows. Units are decimal; KB has no decimals, MB at most one, GB and
//! larger at most two; halves round up and trailing zeros go. `Fixtures/ByteCount` holds the
//! table a Mac printed (Measured on macOS 27.2): under `ru_RU` the separator is a comma, which
//! this English-only text does not follow.

const UNITS: [(&str, u32); 6] = [
    ("KB", 0),
    ("MB", 1),
    ("GB", 2),
    ("TB", 2),
    ("PB", 2),
    ("EB", 2),
];

/// `bytes` in the file style's words.
pub fn file_text(bytes: i64) -> String {
    if bytes == 0 {
        return "Zero KB".into();
    }
    let sign = if bytes < 0 { "-" } else { "" };
    let size = u128::from(bytes.unsigned_abs());
    if size < 1000 {
        let noun = if size == 1 { "byte" } else { "bytes" };
        return format!("{sign}{size} {noun}");
    }
    let mut divisor: u128 = 1;
    let mut shown = String::new();
    for (unit, decimals) in UNITS {
        divisor = divisor.saturating_mul(1000);
        let scale = 10u128.pow(decimals);
        // Half up: twice the value plus one divisor, halved.
        let scaled = (size.saturating_mul(scale).saturating_mul(2) + divisor) / (divisor * 2);
        shown = format!("{sign}{} {unit}", with_decimals(scaled, decimals));
        if scaled < 1000 * scale {
            break;
        }
    }
    shown
}

/// `scaled` hundredths (or tenths) as a number with at most `decimals` places, no trailing zeros.
fn with_decimals(scaled: u128, decimals: u32) -> String {
    let scale = 10u128.pow(decimals);
    let whole = scaled / scale;
    let mut fraction = scaled % scale;
    let mut places = decimals;
    while places > 0 && fraction.is_multiple_of(10) {
        fraction /= 10;
        places -= 1;
    }
    if places == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{fraction:0width$}", width = places as usize)
    }
}
