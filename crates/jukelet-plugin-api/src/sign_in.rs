//! What the host gives a sign-in (contract 0.18): its state, which the service gives back with its answer and by which
//! the host and the source know the answer as that of the sign-in.

/// The longest state the host gives a sign-in.
pub const STATE_MOST: usize = 600;

/// Whether `state` is one the host may give a sign-in: 1 to [`STATE_MOST`] ASCII letters, digits, `-`, `_` and `.`,
/// which an address carries without escaping.
pub fn valid_state(state: &str) -> bool {
    (1..=STATE_MOST).contains(&state.len())
        && (state.bytes())
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    #[test]
    fn a_state_is_short_and_needs_no_escaping() {
        assert!(valid_state("q5Lr0ZbX8wVpT2dHn6cY1A"));
        assert!(valid_state("q5Lr0ZbX8wVpT2dHn6cY1A.aHR0cDovLzE5Mi4wLjIuNw"));
        assert!(valid_state(&"a".repeat(STATE_MOST)));
        for state in ["", "a b", "a&b", "a=b", "a#b", "a/b", "ä", "a%20"] {
            assert!(!valid_state(state), "{state}");
        }
        assert!(!valid_state(&String::from("a").repeat(STATE_MOST + 1)));
    }
}
