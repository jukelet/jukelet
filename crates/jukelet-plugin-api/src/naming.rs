//! How a device's name becomes its identifier for the household (ADR 0029): a word that a configuration can name
//! it by, made the same way by every output that names its devices by what people call them.

use alloc::string::String;

/// The name as a word: lower case, letters without their diacritics, and anything else a single hyphen between
/// letters and digits; empty when the name has neither.
pub fn device_word(text: &str) -> String {
    let mut word = String::new();
    // Marks written after a letter, as a name in decomposed form has them, are left out with the letter kept.
    let letters = (text.chars())
        .flat_map(char::to_lowercase)
        .filter(|character| !('\u{300}'..='\u{36f}').contains(character));
    for character in letters {
        let plain = match character {
            'a'..='z' | '0'..='9' => Some(character),
            'æ' => {
                word.push('a');
                Some('e')
            }
            'œ' => {
                word.push('o');
                Some('e')
            }
            'đ' | 'ð' => Some('d'),
            'ı' => Some('i'),
            'à'..='å' | 'ā' | 'ă' | 'ą' => Some('a'),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => Some('c'),
            'ď' => Some('d'),
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => Some('e'),
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => Some('g'),
            'ĥ' | 'ħ' => Some('h'),
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => Some('i'),
            'ĵ' => Some('j'),
            'ķ' => Some('k'),
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => Some('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => Some('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => Some('o'),
            'ŕ' | 'ŗ' | 'ř' => Some('r'),
            'ß' | 'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => Some('s'),
            'ţ' | 'ť' | 'ŧ' | 'ț' => Some('t'),
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => Some('u'),
            'ŵ' => Some('w'),
            'ý' | 'ÿ' | 'ŷ' => Some('y'),
            'ź' | 'ż' | 'ž' => Some('z'),
            _ => None,
        };
        match plain {
            Some(letter) => word.push(letter),
            None if !word.is_empty() && !word.ends_with('-') => word.push('-'),
            None => {}
        }
    }
    word.trim_end_matches('-').into()
}

#[cfg(test)]
mod tests {
    use super::device_word;

    #[test]
    fn a_name_becomes_a_word_without_diacritics() {
        assert_eq!(device_word("Głośnik Mały"), "glosnik-maly");
        assert_eq!(device_word("  Kitchen -- speaker! "), "kitchen-speaker");
        assert_eq!(device_word("Œuvre Łódź"), "oeuvre-lodz");
        assert_eq!(device_word("Cafe\u{301}"), "cafe");
        assert_eq!(device_word("!?"), "");
    }
}
