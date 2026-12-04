//! Search by letters (F-EXP-4, F-EXP-5, C-17; D119 to D122): the alphabet of a language, which word of a name the keys
//! typed find, and which keys a screen of letters shows.
//!
//! An alphabet is data, `data/alphabets.txt`: a language's letters in their order, each a base letter or a variant of
//! one, as `Ł` is of `L`. A key is labelled with a letter, or with the base letters of a group (D121). A character of a
//! label that is a base letter finds a word that starts with it or with a variant of it, and one that is a variant finds
//! only itself (D120). A word is found by its start, whichever word of the name it is (C-17): "M" finds "Thelonious
//! Monk". Words are told apart by what is neither a letter nor a digit, and compared in capitals. A character the
//! alphabet does not list has the base its Unicode decomposition starts with, so that "E" finds "Émile" in any
//! language.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;
use unicode_normalization::UnicodeNormalization;

/// The alphabets the program knows, as `data/alphabets.txt` writes them.
const ALPHABETS: &str = include_str!("../data/alphabets.txt");

/// The language whose alphabet a profile without one of its own, in a household without one, searches with (D119). A
/// language the alphabets do not know searches with its alphabet too.
pub const DEFAULT_LANGUAGE: &str = "en";

/// The letters of a language, in their order, each with its base letter: itself for a base letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alphabet {
    letters: Vec<(char, char)>,
}

/// The primary subtag of a language tag, in small letters: `pl` of `pl-PL`.
fn primary(language: &str) -> String {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    primary.to_ascii_lowercase()
}

/// The letters `data/alphabets.txt` writes for a language, by its primary subtag.
fn written(language: &str) -> Option<&'static str> {
    let language = primary(language);
    (ALPHABETS.lines())
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(':'))
        .find(|(tag, _)| tag.trim() == language)
        .map(|(_, letters)| letters)
}

/// Whether the alphabets know the language of this tag (D120). One they do not know searches with the alphabet of
/// [`DEFAULT_LANGUAGE`].
pub fn known(language: &str) -> bool {
    written(language).is_some()
}

impl Alphabet {
    /// The alphabet of `language`, or of [`DEFAULT_LANGUAGE`] for none and for one the alphabets do not know.
    pub fn of(language: Option<&str>) -> Self {
        let letters = (language.and_then(written))
            .or_else(|| written(DEFAULT_LANGUAGE))
            .expect("the alphabets have the default language's");
        Self::parse(letters)
    }

    /// The alphabet that a line of `data/alphabets.txt` writes after its colon: letters between spaces, a variant
    /// written with its base after a slash.
    fn parse(letters: &str) -> Self {
        let letters = (letters.split_whitespace())
            .filter_map(|letter| {
                let mut characters = letter.chars();
                let first = characters.next()?;
                let base = match (characters.next(), characters.next()) {
                    (Some('/'), Some(base)) => base,
                    _ => first,
                };
                Some((first, base))
            })
            .collect();
        Self { letters }
    }

    /// The letters, in their order.
    pub fn letters(&self) -> impl Iterator<Item = char> + '_ {
        self.letters.iter().map(|(letter, _)| *letter)
    }

    /// Whether `letter` is a base letter of the alphabet.
    fn is_base(&self, letter: char) -> bool {
        self.letters.contains(&(letter, letter))
    }

    /// The base letter of a capital: as the alphabet lists it, or else as its Unicode decomposition starts.
    pub fn base(&self, character: char) -> char {
        match self.letters.iter().find(|(letter, _)| *letter == character) {
            Some((_, base)) => *base,
            None => fold(character),
        }
    }

    /// Whether a key labelled `label` finds a word whose character at the key's place is the capital `character`.
    fn finds(&self, label: &str, character: char) -> bool {
        label.chars().any(|letter| {
            letter == character || (self.is_base(letter) && self.base(character) == letter)
        })
    }

    /// Whether the start of a word of `name` is what the keys `typed` find, one character after another.
    pub fn matches(&self, typed: &[String], name: &str) -> bool {
        words(name).any(|word| self.starts(typed, &word))
    }

    /// Whether `word`, in capitals, starts with what the keys `typed` find.
    fn starts(&self, typed: &[String], word: &[char]) -> bool {
        word.len() >= typed.len()
            && (typed.iter().zip(word)).all(|(label, character)| self.finds(label, *character))
    }

    /// Adds to `following` the character, in capitals, that comes after what the keys `typed` find in each word of
    /// `name` that starts with it.
    pub fn following(&self, typed: &[String], name: &str, following: &mut BTreeSet<char>) {
        for word in words(name) {
            if self.starts(typed, &word)
                && let Some(next) = word.get(typed.len())
            {
                following.insert(*next);
            }
        }
    }

    /// The keys of a screen of letters, in the alphabet's order: every letter, and the base letters only (D120). Where
    /// `following` is known, only the keys that find one of its characters: what can come next in a word of what the
    /// search has; where it is not, every key.
    pub fn keys(&self, following: Option<&BTreeSet<char>>) -> (Vec<String>, Vec<String>) {
        let finds = |label: &String| match following {
            Some(following) => following.iter().any(|next| self.finds(label, *next)),
            None => true,
        };
        let every: Vec<String> = self.letters().map(String::from).collect();
        let bases = (self.letters.iter())
            .filter(|(letter, base)| letter == base)
            .map(|(letter, _)| String::from(*letter))
            .filter(&finds)
            .collect();
        (every.into_iter().filter(finds).collect(), bases)
    }

    /// The keys within a group of base letters, `group` as its key is labelled: every letter whose base is one of the
    /// group's, and those base letters only, each where `following` has what it finds, as [`keys`](Self::keys) says.
    pub fn within(
        &self,
        group: &str,
        following: Option<&BTreeSet<char>>,
    ) -> (Vec<String>, Vec<String>) {
        let (every, bases) = self.keys(following);
        let inside = |label: &String| {
            (label.chars().next()).is_some_and(|letter| group.contains(self.base(letter)))
        };
        (
            every.into_iter().filter(inside).collect(),
            bases.into_iter().filter(inside).collect(),
        )
    }
}

/// The base letters `bases` in as many groups of letters that follow one another as `most` keys allow, one letter
/// each at least, whose sizes differ by one at most, the larger first; each labelled with its letters (D121): a screen
/// that has room for no more keys than that shows the groups.
pub fn groups(bases: &[String], most: usize) -> Vec<String> {
    let count = most.max(1).min(bases.len());
    let mut groups = Vec::with_capacity(count);
    let mut rest = bases;
    for group in 0..count {
        let size = bases.len() / count + usize::from(group < bases.len() % count);
        let (taken, left) = rest.split_at(size);
        groups.push(taken.concat());
        rest = left;
    }
    groups
}

/// The words of a name, each as its characters in capitals. The name is composed first (NFC), so that a letter
/// written as a base and a combining mark, as some tags and feeds write them, is one letter of its word.
fn words(name: &str) -> impl Iterator<Item = Vec<char>> {
    let composed: String = name.nfc().collect();
    let words: Vec<Vec<char>> = (composed.split(|character: char| !character.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().flat_map(char::to_uppercase).collect())
        .collect();
    words.into_iter()
}

/// The character a capital's canonical decomposition starts with: `E` of `É`, `И` of `Й`; the capital itself where it
/// has none.
fn fold(character: char) -> char {
    let mut first = None;
    unicode_normalization::char::decompose_canonical(character, |part| {
        first.get_or_insert(part);
    });
    first.unwrap_or(character)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn typed(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| String::from(*key)).collect()
    }

    #[test]
    fn every_alphabet_is_capitals_each_once_and_every_variant_has_its_base_before_it() {
        for line in ALPHABETS.lines().filter(|line| !line.starts_with('#')) {
            let (language, letters) = line.split_once(':').expect("a line names its language");
            let alphabet = Alphabet::parse(letters);
            assert!(!alphabet.letters.is_empty(), "{language}");
            let mut seen = BTreeSet::new();
            for (letter, base) in &alphabet.letters {
                assert!(letter.is_alphabetic(), "{language}: {letter}");
                assert!(
                    letter.to_uppercase().eq([*letter]),
                    "{language}: {letter} is no capital"
                );
                assert!(seen.insert(*letter), "{language}: {letter} twice");
                assert!(
                    seen.contains(base),
                    "{language}: the base of {letter} is not before it"
                );
                assert!(
                    alphabet.is_base(*base),
                    "{language}: {base} is no base letter"
                );
            }
        }
    }

    #[test]
    fn a_language_is_known_by_its_primary_subtag_and_an_unknown_one_has_the_latin_letters() {
        assert!(known("pl-PL") && known("PL") && known("uk"));
        assert!(!known("xx"));
        assert_eq!(Alphabet::of(Some("xx")), Alphabet::of(None));
        assert_eq!(Alphabet::of(Some("pl")).letters().count(), 35);
        assert_eq!(Alphabet::of(None).letters().count(), 26);
    }

    #[test]
    fn a_key_finds_the_start_of_any_word_and_a_base_letter_its_variants_too() {
        let polish = Alphabet::of(Some("pl"));
        // C-17: the start of any word, whatever case.
        assert!(polish.matches(&typed(&["M"]), "Thelonious Monk"));
        assert!(polish.matches(&typed(&["M", "O"]), "Thelonious monk"));
        assert!(!polish.matches(&typed(&["M", "A"]), "Thelonious Monk"));
        // D120: a base letter finds its variants; a variant finds only itself.
        assert!(polish.matches(&typed(&["L"]), "Łódź"));
        assert!(polish.matches(&typed(&["Ł"]), "Łódź"));
        assert!(!polish.matches(&typed(&["Ł"]), "Lis"));
        assert!(polish.matches(&typed(&["L", "O"]), "Łódź"));
        // A letter the alphabet does not list has the base its decomposition starts with.
        assert!(polish.matches(&typed(&["E"]), "Émile"));
        assert!(Alphabet::of(Some("de")).matches(&typed(&["A"]), "Äpfel"));
        assert!(Alphabet::of(Some("ru")).matches(&typed(&["И"]), "Йод"));
        // A group finds what each of its letters does (D121).
        assert!(polish.matches(&typed(&["KLM"]), "Łódź"));
        assert!(!polish.matches(&typed(&["ABC"]), "Łódź"));
        // A name written with combining marks is composed first: "E" and a mark is one letter.
        assert!(polish.matches(&typed(&["E", "M"]), "E\u{301}mile"));
        assert!(!polish.matches(&typed(&["M"]), "E\u{301}mile"));
        assert!(polish.matches(&typed(&["L", "Ó"]), "Ło\u{301}dź"));
        // Digits part no words, and nothing typed finds every name.
        assert!(!polish.matches(&typed(&["T"]), "3 świnki"));
        assert!(polish.matches(&[], "3 świnki"));
    }

    #[test]
    fn the_keys_are_those_that_find_what_can_come_next() {
        let polish = Alphabet::of(Some("pl"));
        let mut following = BTreeSet::new();
        for name in ["Łódź", "Lis", "Zebra", "Żaba"] {
            polish.following(&[], name, &mut following);
        }
        let (every, bases) = polish.keys(Some(&following));
        assert_eq!(every, ["L", "Ł", "Z", "Ż"]);
        assert_eq!(bases, ["L", "Z"]);
        let mut after = BTreeSet::new();
        polish.following(&typed(&["L"]), "Łódź", &mut after);
        polish.following(&typed(&["L"]), "Lis", &mut after);
        assert_eq!(after, BTreeSet::from(['I', 'Ó']));
        assert_eq!(polish.keys(Some(&after)).1, ["I", "O"]);
        assert_eq!(polish.keys(None).0.len(), 35);
        assert_eq!(polish.within("KLM", None).0, ["K", "L", "Ł", "M"]);
        assert_eq!(polish.within("KLM", Some(&following)).1, ["L"]);
    }

    #[test]
    fn base_letters_are_grouped_into_at_most_so_many_keys_as_evenly_as_they_can_be() {
        let bases = Alphabet::of(None).keys(None).1;
        assert_eq!(
            groups(&bases, 9),
            ["ABC", "DEF", "GHI", "JKL", "MNO", "PQR", "STU", "VWX", "YZ"]
        );
        assert_eq!(
            groups(&bases, 5),
            ["ABCDEF", "GHIJK", "LMNOP", "QRSTU", "VWXYZ"]
        );
        assert_eq!(groups(&bases[..7], 6), ["AB", "C", "D", "E", "F", "G"]);
        assert_eq!(groups(&bases[..2], 5), ["A", "B"]);
        assert!(groups(&[], 5).is_empty());
        assert_eq!(groups(&bases, 0), vec![bases.concat()]);
    }
}
