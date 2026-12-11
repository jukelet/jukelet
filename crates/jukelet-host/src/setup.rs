//! The setup code of a node without users (ADR 0023): what proves that whoever makes the first administrator is at
//! the device, since only there can it be read.
//!
//! A node that has no user makes a code and shows it where a person at the device sees it: its log, its console and,
//! when the page of the setup asks for it, its control surfaces. The code is kept in memory only, and a new one is made
//! each time the node is without a user: at a start, or when its users are all taken away. It is eight characters of
//! Crockford's base32, 40 random bits, shown as two groups of four (`7KQM-2XRB`). It is entered without regard to case,
//! spaces or the hyphen, with `I` and `L` read as `1` and `O` as `0`, as Crockford's alphabet reads them, so that what
//! is misread from a key is still right; it is compared in constant time. After [`WRONG_ENTRIES`] wrong entries the
//! node makes a new code and says it again. That limits how many guesses meet one code, not how many are made: each
//! still has one chance in 2^40, and nothing here limits how fast they come, which is for whatever receives them to
//! limit, for each sender. Whoever may enter codes can also make the node change its code, which a person at the device
//! then reads anew.

use crate::identity::same;
use std::fmt;

/// How many characters a code has.
pub const LENGTH: usize = 8;

/// How many characters a group of a code, as it is shown, has.
pub const GROUP: usize = 4;

/// How many wrong entries a code takes before the node makes a new one.
pub const WRONG_ENTRIES: u32 = 5;

/// Crockford's base32 alphabet: the digits and the capital letters without I, L, O and U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A setup code. It is not printed by `Debug`: it is shown where it is meant to be shown, and nowhere else.
#[derive(Clone, PartialEq, Eq)]
pub struct SetupCode {
    /// The characters, each one of [`ALPHABET`].
    code: [u8; LENGTH],
}

impl fmt::Debug for SetupCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupCode").finish_non_exhaustive()
    }
}

impl SetupCode {
    /// A new code of random characters, drawn from the system's source of randomness.
    pub fn new() -> Result<Self, String> {
        let mut bytes = [0; LENGTH];
        crate::identity::random(&mut bytes)?;
        // 256 is a multiple of 32, so each character is as likely as any other.
        Ok(Self {
            code: bytes.map(|byte| ALPHABET[usize::from(byte % 32)]),
        })
    }

    /// The code as people read it: two groups of four, with a hyphen between them, as `7KQM-2XRB`.
    pub fn shown(&self) -> String {
        self.groups().join("-")
    }

    /// The groups of the code, as they are shown, each on a row of keys of a control surface.
    pub fn groups(&self) -> Vec<String> {
        (self.code.chunks(GROUP))
            .map(|group| String::from_utf8_lossy(group).into_owned())
            .collect()
    }

    /// Whether `entered` is this code: read as [`normalised`] reads it and compared in a time that does not depend
    /// on how much of it is right.
    pub fn is(&self, entered: &str) -> bool {
        match normalised(entered) {
            Some(entered) => same(&entered, &self.code),
            None => false,
        }
    }
}

/// A code as it was entered, in the characters of the alphabet: capital letters for small ones, `1` for `I` and `L`,
/// `0` for `O`, and without white space and hyphens. Nothing for text with a character the alphabet does not read, or of
/// another length than a code's.
fn normalised(entered: &str) -> Option<Vec<u8>> {
    let mut read = Vec::with_capacity(LENGTH);
    for character in entered.chars() {
        let character = match character.to_ascii_uppercase() {
            space if space.is_whitespace() => continue,
            '-' => continue,
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        };
        let byte = u8::try_from(character).ok()?;
        if !ALPHABET.contains(&byte) || read.len() == LENGTH {
            return None;
        }
        read.push(byte);
    }
    (read.len() == LENGTH).then_some(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(text: &str) -> SetupCode {
        SetupCode {
            code: text.as_bytes().try_into().unwrap(),
        }
    }

    #[test]
    fn a_code_is_eight_characters_of_crockfords_alphabet_in_two_groups() {
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let made = SetupCode::new().unwrap();
            let shown = made.shown();
            assert_eq!(shown.len(), LENGTH + 1, "{shown}");
            assert_eq!(&shown[4..5], "-", "{shown}");
            assert_eq!(made.groups(), [&shown[..4], &shown[5..]]);
            for byte in shown.bytes().filter(|byte| *byte != b'-') {
                assert!(ALPHABET.contains(&byte), "{shown}");
                assert!(!b"ILOU".contains(&byte), "{shown}");
            }
            assert!(made.is(&shown));
            seen.insert(shown);
        }
        // 40 random bits: two hundred codes are two hundred different ones.
        assert_eq!(seen.len(), 200);
    }

    #[test]
    fn a_code_is_entered_without_regard_to_case_spaces_hyphens_and_letters_like_digits() {
        let made = code("7KQM1XR0");
        for entered in [
            "7KQM-1XR0",
            "7KQM1XR0",
            "7kqm-1xr0",
            " 7kqm 1xr0 ",
            "7-k-q-m-1-x-r-0",
            "7KQM-IXRO",
            "7KQM-lXRo",
            "7kqm-Lxro",
            "7KQM-1XR0\n",
            "7KQM\t1XR0",
        ] {
            assert!(made.is(entered), "{entered}");
        }
        for entered in [
            "",
            "7KQM-1XR",
            "7KQM-1XR00",
            "7KQM-1XR8",
            "8KQM-1XR0",
            "7KQM_1XR0",
            "7KQM-1XRU",
            "7KQM–1XR0",
            "７KQM-1XR0",
        ] {
            assert!(!made.is(entered), "{entered:?}");
        }
    }

    #[test]
    fn a_code_is_not_printed() {
        let made = code("7KQM2XRB");
        let printed = format!("{made:?}");
        assert!(!printed.contains("7KQM"), "{printed}");
        assert!(!printed.contains("2XRB"), "{printed}");
    }
}
