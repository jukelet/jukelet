//! The digits that identifiers made by the program are written in: Crockford's base 32 in lower case, most
//! significant first, so that identifiers of one kind order by their text as by their value.

/// Crockford's base 32, lower case: no `i`, `l`, `o` or `u`.
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// Why a text is not `N` digits of a value of some bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unread {
    /// It does not have `N` characters.
    Length,
    /// A character is not a lower-case digit of Crockford's base 32.
    Digit,
    /// The digits encode more bits than the value has.
    Range,
}

/// The value written as `N` digits. The value must fit in them: the digits hold its lowest `5 * N` bits.
pub(super) fn write<const N: usize>(value: u128) -> [u8; N] {
    let mut text = [0; N];
    for (index, digit) in text.iter_mut().enumerate() {
        let shift = 5 * (N - 1 - index);
        *digit = ALPHABET[(value >> shift) as usize & 31];
    }
    text
}

/// The value of exactly `N` digits that encode at most `bits` bits, as [`write`] writes it. Another spelling, such as
/// upper-case letters, is refused, not normalised: identifiers are compared as text in configuration and state.
pub(super) fn read<const N: usize>(text: &str, bits: u32) -> Result<u128, Unread> {
    if text.len() != N {
        return Err(Unread::Length);
    }
    // The first digit carries what is left of the bits after the others' five each.
    let first = (1u32 << (bits - 5 * (N as u32 - 1))) - 1;
    let mut value: u128 = 0;
    for (index, character) in text.bytes().enumerate() {
        let digit = ALPHABET
            .iter()
            .position(|&known| known == character)
            .ok_or(Unread::Digit)?;
        if index == 0 && digit as u32 > first {
            return Err(Unread::Range);
        }
        value = value << 5 | digit as u128;
    }
    Ok(value)
}
