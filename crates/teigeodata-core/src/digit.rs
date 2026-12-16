//! Decimal digits in any script, without Unicode's tables: a code typed in Devanagari digits
//! (`४४६००`) reads as `44600`, and a name holding a digit of any script reads as a code
//! (D-406). Small enough for every WebAssembly build.

/// The first code point of each block of ten decimal digits that is not ASCII (Unicode's
/// decimal-digit category, the blocks of the BMP).
const ZEROS: [u32; 36] = [
    0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66,
    0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
];

/// The value of `c` as a decimal digit of any script: ASCII, a BMP block of decimal digits,
/// or one of the mathematical digits; `None` for anything else.
///
/// ```
/// use teigeodata_core::digit::decimal;
/// assert_eq!(decimal('7'), Some(7));
/// assert_eq!(decimal('४'), Some(4)); // Devanagari
/// assert_eq!(decimal('٣'), Some(3)); // Arabic-Indic
/// assert_eq!(decimal('a'), None);
/// ```
#[must_use]
pub fn decimal(c: char) -> Option<u8> {
    let u = u32::from(c);
    let value = |d: u32| u8::try_from(d).ok();
    match u {
        0x30..=0x39 => value(u - 0x30),
        // The mathematical digits: five styles of ten.
        0x1_D7CE..0x1_D800 => value((u - 0x1_D7CE) % 10),
        _ => ZEROS
            .iter()
            .find(|&&z| (z..z + 10).contains(&u))
            .and_then(|&z| value(u - z)),
    }
}

#[cfg(test)]
mod tests {
    use super::{ZEROS, decimal};

    /// Every block's ten digits read 0 to 9, and the code points just around a block do not.
    #[test]
    fn every_block_reads_zero_to_nine() {
        for z in ZEROS {
            for d in 0..10 {
                let c = char::from_u32(z + d).unwrap_or_default();
                assert_eq!(decimal(c), u8::try_from(d).ok(), "{z:#x}+{d}");
            }
        }
        assert_eq!(decimal('/'), None);
        assert_eq!(decimal(':'), None);
        assert_eq!(decimal('\u{1D7D8}'), Some(0));
    }

    /// Numbers that are not decimal digits are not read as digits: they are not a code's.
    #[test]
    fn other_numbers_are_not_digits() {
        for c in ['½', '²', 'Ⅻ', '①', '௰', '〇'] {
            assert_eq!(decimal(c), None, "{c}");
        }
    }
}
