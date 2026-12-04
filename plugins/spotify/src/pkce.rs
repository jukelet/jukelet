//! The proof key of a sign-in (PKCE, RFC 7636): a secret the node makes for one sign-in and shows the service only
//! as its hash, so that the code the listener carries back is worth nothing to anyone else. The service asks for a
//! verifier of 43 to 128 characters of letters, digits and `-._~`, and for the method `S256`.

use sha2::{Digest, Sha256};

/// How many random bytes a verifier is made of; written in base64url they are 64 characters.
pub const VERIFIER_BYTES: usize = 48;

/// How many random bytes the `state` of a sign-in is made of.
pub const STATE_BYTES: usize = 16;

/// Writes bytes in base64url without padding (RFC 4648, section 5).
pub fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut written = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let sextets = [
            group[0] >> 2,
            (group[0] & 0b11) << 4 | group[1] >> 4,
            (group[1] & 0b1111) << 2 | group[2] >> 6,
            group[2] & 0b11_1111,
        ];
        for sextet in &sextets[..chunk.len() + 1] {
            written.push(char::from(ALPHABET[usize::from(*sextet)]));
        }
    }
    written
}

/// The verifier made of random bytes.
pub fn verifier(random: &[u8; VERIFIER_BYTES]) -> String {
    base64url(random)
}

/// The challenge of a verifier: its SHA-256 in base64url (`S256`).
pub fn challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_is_written_as_the_standard_says() {
        // The examples of RFC 4648, section 10, without their padding.
        for (bytes, written) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64url(bytes.as_bytes()), written);
        }
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn the_challenge_is_that_of_the_standards_example() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_verifier_has_the_length_and_the_characters_the_service_asks_for() {
        let made = verifier(&[0xa7; VERIFIER_BYTES]);
        assert_eq!(made.len(), 64);
        assert!(
            made.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
