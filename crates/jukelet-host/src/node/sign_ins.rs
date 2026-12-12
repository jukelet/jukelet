//! The states the node gives the sign-ins it begins (F-SRC-9). A state is the answer's proof that it belongs to a
//! sign-in this node began: the service gives it back with its answer, and a source takes an answer only with the
//! state of its sign-in. The node makes it of random bytes of the system's, new for each sign-in.

/// How many random bytes the check of a state is made of: 128 bits, as many as nobody guesses.
const CHECK_BYTES: usize = 16;

/// A new check: random bytes of the system's, in base64url without padding.
pub(super) fn check() -> Result<String, String> {
    let mut bytes = [0; CHECK_BYTES];
    crate::identity::random(&mut bytes)?;
    Ok(base64url(&bytes))
}

/// Bytes in base64url without padding (RFC 4648, section 5).
pub(super) fn base64url(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let joined = (group.iter().enumerate()).fold(0u32, |joined, (at, byte)| {
            joined | u32::from(*byte) << (16 - 8 * at)
        });
        for at in 0..=group.len() {
            text.push(char::from(LETTERS[(joined >> (18 - 6 * at)) as usize & 63]));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_written_in_base64url_without_padding() {
        // The vectors of RFC 4648, section 10, without their padding, and letters only base64url has.
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64url(bytes.as_bytes()), text);
        }
        assert_eq!(base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
    }

    #[test]
    fn a_check_is_new_each_time_and_a_valid_state() {
        let (one, two) = (check().unwrap(), check().unwrap());
        assert_ne!(one, two);
        assert_eq!(one.len(), 22);
        assert!(jukelet_plugin_api::sign_in::valid_state(&one), "{one}");
    }
}
