//! Names valid as text in every script (TG-40): what a shipped name must be so every renderer
//! draws it as written, with no dotted circle and no invisible character left over.
//!
//! - **NFC.** One spelling per text, so equal names compare equal byte for byte.
//! - **No broken conjunct.** In the Indic scripts (Devanagari to Malayalam, and Sinhala) a
//!   virama directly before a dependent vowel sign of its own script cannot be shaped: the
//!   vowel sign is drawn on a dotted circle. A source wrote "माछापुच्छ्र्े" for "माछापुच्छ्रे"
//!   (U+094D U+0947). The virama goes; the vowel sign stays.
//! - **No stray joiner.** ZWJ and ZWNJ shape the letters on either side of them (a half form,
//!   Persian's word-internal break), so each stands between two letters or marks. One at
//!   either end of a word, beside a space or punctuation, or beside another joiner does
//!   nothing a reader can see, and breaks matching on the bytes: it goes.
//!
//! The rules hold for every script; Myanmar's asat and Thai's phinthu, which also have the
//! virama combining class, are not in the Indic blocks and are left as they are.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark, is_nfc};

const ZWNJ: char = '\u{200C}';
const ZWJ: char = '\u{200D}';

/// What is wrong with a name's text; the first found, in the order listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Flaw {
    /// Not in Unicode Normalization Form C.
    NotNfc,
    /// An Indic virama directly before a dependent vowel sign of its script.
    BrokenConjunct,
    /// A ZWJ or ZWNJ that is not between two letters or marks.
    StrayJoiner,
}

impl core::fmt::Display for Flaw {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NotNfc => "not in NFC",
            Self::BrokenConjunct => "a virama before a vowel sign",
            Self::StrayJoiner => "a joiner not between two letters",
        })
    }
}

/// The first [`Flaw`] of `text`, or `None` when it is valid.
#[must_use]
pub fn flaw(text: &str) -> Option<Flaw> {
    if !is_nfc(text) {
        return Some(Flaw::NotNfc);
    }
    if text.is_ascii() {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut stray = false;
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        if next.is_some_and(|n| broken(c, n)) {
            return Some(Flaw::BrokenConjunct);
        }
        stray |= is_joiner(c) && !joins(i.checked_sub(1).and_then(|p| chars.get(p)), next);
    }
    stray.then_some(Flaw::StrayJoiner)
}

/// `text` made valid: the broken conjuncts' viramas and the stray joiners removed, then NFC.
/// Borrowed when it was valid already.
#[must_use]
pub fn tidy(text: &str) -> Cow<'_, str> {
    if flaw(text).is_none() {
        return Cow::Borrowed(text);
    }
    // NFC first, so the rules see composed text; then the broken conjuncts' viramas, then
    // the joiners against what is left; the removals can bring marks together, so the text
    // is composed again at the end.
    let chars: Vec<char> = text.nfc().collect();
    let kept: Vec<char> = chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| !chars.get(i + 1).is_some_and(|&n| broken(c, n)))
        .map(|(_, &c)| c)
        .collect();
    let mut out: Vec<char> = Vec::with_capacity(kept.len());
    for (i, &c) in kept.iter().enumerate() {
        // A stray joiner before this one is already gone from `out`.
        if is_joiner(c) && !joins(out.last(), kept.get(i + 1).copied()) {
            continue;
        }
        out.push(c);
    }
    Cow::Owned(out.into_iter().collect::<String>().nfc().collect())
}

const fn is_joiner(c: char) -> bool {
    matches!(c, ZWNJ | ZWJ)
}

/// Whether a joiner between `before` and `after` stands between two letters or marks.
fn joins(before: Option<&char>, after: Option<char>) -> bool {
    let shaped = |c: char| !is_joiner(c) && (c.is_alphabetic() || is_combining_mark(c));
    before.is_some_and(|&b| shaped(b)) && after.is_some_and(shaped)
}

/// Whether `c` is an Indic virama and `next` a dependent vowel sign of its script.
fn broken(c: char, next: char) -> bool {
    let (c, n) = (u32::from(c), u32::from(next));
    match c {
        // Devanagari to Malayalam: blocks of 128, the virama at 0x4D of each.
        0x0900..=0x0D7F if c & 0x7F == 0x4D => {
            let block = c & !0x7F;
            n & !0x7F == block
                && matches!(n & 0x7F, 0x3E..=0x4C | 0x4E | 0x4F | 0x55..=0x57 | 0x62 | 0x63)
        }
        // Sinhala: the al-lakuna, then the vowel signs.
        0x0DCA => matches!(n, 0x0DCF..=0x0DDF | 0x0DF2 | 0x0DF3),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Flaw, flaw, tidy};

    #[test]
    fn a_virama_before_a_vowel_sign_goes() {
        let broken = "माछापुच्छ्र्े";
        assert_eq!(flaw(broken), Some(Flaw::BrokenConjunct));
        assert_eq!(tidy(broken), "माछापुच्छ्रे");
        assert_eq!(flaw("माछापुच्छ्रे"), None);
        // Bengali and Sinhala, by the same rule.
        assert_eq!(tidy("ক্ি"), "কি");
        assert_eq!(tidy("ක්ා"), "කා");
    }

    #[test]
    fn a_conjunct_and_a_word_final_virama_stay() {
        for ok in ["काठमाडौं", "क्ष", "पश्चिम", "जगत्", "ශ්‍රී ලංකා"]
        {
            assert_eq!(flaw(ok), None, "{ok}");
            assert!(matches!(tidy(ok), alloc::borrow::Cow::Borrowed(_)), "{ok}");
        }
    }

    #[test]
    fn a_joiner_between_letters_stays_and_a_stray_one_goes() {
        // Persian's word-internal ZWNJ, a Devanagari half form by ZWJ, Sinhala's yansaya.
        for ok in ["می\u{200C}خواهم", "क्\u{200D}ष", "ශ්\u{200D}රී"] {
            assert_eq!(flaw(ok), None, "{ok}");
        }
        assert_eq!(flaw("\u{200D}Pokhara"), Some(Flaw::StrayJoiner));
        assert_eq!(tidy("\u{200D}Pokhara\u{200C}"), "Pokhara");
        assert_eq!(tidy("नेपाल\u{200C} राष्ट्र"), "नेपाल राष्ट्र");
        assert_eq!(tidy("क\u{200D}\u{200D}ष"), "क\u{200D}ष");
    }

    #[test]
    fn text_is_composed() {
        let decomposed = "Lalitpur Mahanagarpalika e\u{301}";
        assert_eq!(flaw(decomposed), Some(Flaw::NotNfc));
        assert_eq!(tidy(decomposed), "Lalitpur Mahanagarpalika é");
        assert_eq!(flaw("Kathmandu"), None);
    }

    /// The rules never undo themselves: a tidied text is valid, and tidying it again is the
    /// identity.
    #[test]
    fn tidy_is_valid_and_idempotent() {
        let samples = [
            "माछापुच्छ्र्े\u{200D}",
            "\u{200C}\u{200C}ক্ি",
            "e\u{301}\u{200D} x",
            "क्\u{200D}\u{94D}\u{947}",
            "\u{200D}",
            "",
        ];
        for s in samples {
            let t: alloc::string::String = tidy(s).into_owned();
            assert_eq!(flaw(&t), None, "{s:?} -> {t:?}");
            assert_eq!(tidy(&t), t.as_str());
        }
    }
}
