use super::Slug;
use core::fmt;
use core::str::FromStr;
use sha2::{Digest, Sha256};

const PREFIX: &str = "itm_";
const DIGITS: usize = 26;
/// Crockford's base 32, lower case: no `i`, `l`, `o` or `u`.
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// The identifier of an item: `itm_` and 26 characters.
///
/// An item keeps its identifier for life, also when its source renumbers it (A-8). The identifier is derived
/// from the source kind and the external identifier under which the item was first seen, so two nodes that see
/// the same album agree without talking to each other (F-NODE-3, ADR 0020).
///
/// The value is the first 128 bits of SHA-256 over the source kind, a zero byte and the external identifier,
/// written as 26 digits of Crockford's base 32 in lower case, most significant first. This derivation is part of
/// the stored data: changing it would give every item a new identifier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(u128);

impl ItemId {
    /// The identifier of the item that the source of kind `source_kind` knows as `external_id`.
    ///
    /// The external identifier is taken byte for byte: a plugin must report the same item with the same
    /// spelling every time.
    pub fn derive(source_kind: &Slug, external_id: &str) -> Self {
        let mut hash = Sha256::new();
        hash.update(source_kind.as_str().as_bytes());
        // A slug cannot contain a zero byte, so no two pairs give the same input.
        hash.update([0]);
        hash.update(external_id.as_bytes());
        let digest = hash.finalize();
        let mut first = [0; 16];
        first.copy_from_slice(&digest[..16]);
        Self(u128::from_be_bytes(first))
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text = [0; DIGITS];
        for (index, digit) in text.iter_mut().enumerate() {
            let shift = 5 * (DIGITS - 1 - index);
            *digit = ALPHABET[(self.0 >> shift) as usize & 31];
        }
        f.write_str(PREFIX)?;
        f.write_str(core::str::from_utf8(&text).expect("the alphabet is ASCII"))
    }
}

impl fmt::Debug for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ItemId({self})")
    }
}

impl FromStr for ItemId {
    type Err = ParseItemIdError;

    /// Accepts exactly what `Display` writes: identifiers are compared as text in configuration and state, so
    /// an upper-case or otherwise alternative spelling is refused, not normalised.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.strip_prefix(PREFIX).ok_or(ParseItemIdError::Prefix)?;
        if digits.len() != DIGITS {
            return Err(ParseItemIdError::Length);
        }
        let mut value: u128 = 0;
        for (index, character) in digits.bytes().enumerate() {
            let digit = ALPHABET
                .iter()
                .position(|&known| known == character)
                .ok_or(ParseItemIdError::Digit)?;
            // 26 digits hold 130 bits; the first may only carry the top three of the 128.
            if index == 0 && digit > 7 {
                return Err(ParseItemIdError::Range);
            }
            value = value << 5 | digit as u128;
        }
        Ok(Self(value))
    }
}

/// Why a text is not an item identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseItemIdError {
    /// It does not start with `itm_`.
    Prefix,
    /// It does not have 26 characters after the prefix.
    Length,
    /// A character is not a lower-case digit of Crockford's base 32.
    Digit,
    /// The digits encode more than 128 bits.
    Range,
}

impl fmt::Display for ParseItemIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Prefix => "an item identifier starts with 'itm_'",
            Self::Length => "an item identifier has 26 characters after 'itm_'",
            Self::Digit => "an item identifier uses the digits 0-9 and the lower-case letters except i, l, o and u",
            Self::Range => "the first character after 'itm_' must be between 0 and 7",
        })
    }
}

impl core::error::Error for ParseItemIdError {}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn kind(text: &str) -> Slug {
        text.parse().unwrap()
    }

    /// Fixed values, computed outside this crate (see the pull request that added them). They must never
    /// change: stored progress and history refer to items by these identifiers.
    #[test]
    fn derivation_is_stable() {
        let cases = [
            (
                "spotify",
                "spotify:album:4aawyAB9vmqN3uQ7FjRGTy",
                "itm_1j1yx5nh3z2vfk1zg16bd8vjmc",
            ),
            (
                "local-files",
                "Bajki/Baśnie braci Grimm/01 Jaś i Małgosia.mp3",
                "itm_2desatmxhkthy2qgfcqqyk8q20",
            ),
            ("radio", "", "itm_72x8ws9vs0ytzn5rbpe61m8ngr"),
        ];
        for (source_kind, external_id, expected) in cases {
            assert_eq!(
                ItemId::derive(&kind(source_kind), external_id).to_string(),
                expected
            );
        }
    }

    #[test]
    fn the_same_external_identifier_at_two_sources_is_two_items() {
        assert_ne!(
            ItemId::derive(&kind("spotify"), "42"),
            ItemId::derive(&kind("jellyfin"), "42")
        );
    }

    #[test]
    fn kind_and_external_identifier_do_not_run_together() {
        assert_ne!(
            ItemId::derive(&kind("radio"), "1-live"),
            ItemId::derive(&kind("radio-1"), "live")
        );
    }

    #[test]
    fn text_form_round_trips() {
        let extremes = [
            ItemId(0),
            ItemId(1),
            ItemId(u128::MAX),
            ItemId(1 << 127),
            ItemId(31 << 120),
        ];
        let derived = (0..200).map(|n| ItemId::derive(&kind("radio"), &n.to_string()));
        for id in extremes.into_iter().chain(derived) {
            let text = id.to_string();
            assert_eq!(text.len(), 30);
            assert_eq!(text.parse(), Ok(id), "{text}");
        }
        assert_eq!(ItemId(0).to_string(), "itm_00000000000000000000000000");
        assert_eq!(
            ItemId(u128::MAX).to_string(),
            "itm_7zzzzzzzzzzzzzzzzzzzzzzzzz"
        );
    }

    #[test]
    fn text_order_is_value_order() {
        let mut ids: alloc::vec::Vec<ItemId> = (0..200)
            .map(|n| ItemId::derive(&kind("radio"), &n.to_string()))
            .collect();
        ids.sort();
        let texts: alloc::vec::Vec<_> = ids.iter().map(ItemId::to_string).collect();
        assert!(texts.is_sorted());
    }

    #[test]
    fn other_spellings_are_refused() {
        let cases = [
            ("01hq3v8k2m9x7c4t6b5n0d1f2g", ParseItemIdError::Prefix),
            ("ITM_01hq3v8k2m9x7c4t6b5n0d1f2g", ParseItemIdError::Prefix),
            ("itm_01hq3v8k2m9x7c4t6b5n0d1f2", ParseItemIdError::Length),
            ("itm_01hq3v8k2m9x7c4t6b5n0d1f2g0", ParseItemIdError::Length),
            ("itm_01HQ3V8K2M9X7C4T6B5N0D1F2G", ParseItemIdError::Digit),
            ("itm_01hq3v8k2m9x7c4t6b5n0d1f2l", ParseItemIdError::Digit),
            // 26 bytes, of which two are one letter outside ASCII.
            ("itm_01hq3v8k2m9x7c4t6b5n0d1fś", ParseItemIdError::Digit),
            ("itm_81hq3v8k2m9x7c4t6b5n0d1f2g", ParseItemIdError::Range),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<ItemId>(), Err(reason), "{text:?}");
        }
        // The example of `docs/config-schema.md` is well formed.
        assert!("itm_01hq3v8k2m9x7c4t6b5n0d1f2g".parse::<ItemId>().is_ok());
    }
}
