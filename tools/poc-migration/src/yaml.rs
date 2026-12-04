//! A value of a configuration document and its text as YAML.
//!
//! The documents are restricted to the JSON data model (ADR 0005). A map keeps the order its entries were added
//! in, so that a document reads in the order of the configuration it was made from.

use std::fmt::Write as _;

/// The longest line a map or a list is written on before it is broken into one line for each entry.
const WIDTH: usize = 110;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Yaml {
    Text(String),
    Number(i64),
    Bool(bool),
    List(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl From<&str> for Yaml {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Yaml {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&String> for Yaml {
    fn from(text: &String) -> Self {
        Self::Text(text.clone())
    }
}

impl From<i64> for Yaml {
    fn from(number: i64) -> Self {
        Self::Number(number)
    }
}

impl From<bool> for Yaml {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Vec<Yaml>> for Yaml {
    fn from(list: Vec<Yaml>) -> Self {
        Self::List(list)
    }
}

impl From<Vec<(String, Yaml)>> for Yaml {
    fn from(map: Vec<(String, Yaml)>) -> Self {
        Self::Map(map)
    }
}

/// A map from the entries given, in their order.
pub fn map<const N: usize>(entries: [(&str, Yaml); N]) -> Yaml {
    Yaml::Map(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// A list of texts.
pub fn texts<'a>(texts: impl IntoIterator<Item = &'a String>) -> Yaml {
    Yaml::List(texts.into_iter().map(Yaml::from).collect())
}

/// Whether a text can be written without quotes, as a value or a key, in block and in flow style: it starts with a
/// letter, holds letters, digits, spaces and `. _ / -` only, and is no word that YAML reads as something else.
fn plain(text: &str) -> bool {
    let word = |character: char| character.is_alphanumeric() || "._/-".contains(character);
    let reserved = ["true", "false", "null", "yes", "no", "on", "off", "y", "n"];
    text.chars().next().is_some_and(char::is_alphabetic)
        && text
            .chars()
            .all(|character| word(character) || character == ' ')
        && !text.ends_with(' ')
        && !text.contains("  ")
        && !text.contains(" -")
        && !reserved.contains(&text.to_lowercase().as_str())
}

/// A text as YAML: plain where that is safe, else in double quotes with the escapes YAML shares with JSON.
fn scalar(text: &str) -> String {
    if plain(text) {
        return text.to_owned();
    }
    let mut quoted = String::from('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(quoted, "\\u{:04x}", u32::from(control));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// How deep maps and lists are nested in a value: 0 for a text, a number or a boolean.
fn depth(value: &Yaml) -> usize {
    match value {
        Yaml::List(list) => 1 + list.iter().map(depth).max().unwrap_or(0),
        Yaml::Map(map) => 1 + map.iter().map(|(_, value)| depth(value)).max().unwrap_or(0),
        _ => 0,
    }
}

/// A value on one line, in flow style.
fn flow(value: &Yaml) -> String {
    match value {
        Yaml::Text(text) => scalar(text),
        Yaml::Number(number) => number.to_string(),
        Yaml::Bool(value) => value.to_string(),
        Yaml::List(list) => {
            let entries: Vec<String> = list.iter().map(flow).collect();
            format!("[{}]", entries.join(", "))
        }
        Yaml::Map(map) if map.is_empty() => "{}".to_owned(),
        Yaml::Map(map) => {
            let entries: Vec<String> = (map.iter())
                .map(|(key, value)| format!("{}: {}", scalar(key), flow(value)))
                .collect();
            format!("{{ {} }}", entries.join(", "))
        }
    }
}

/// Whether a value is written on the line of its key, of which `used` characters are taken: a value that is no map
/// or list, an empty one, or one nested at most two deep that fits.
fn fits(value: &Yaml, used: usize) -> bool {
    let empty = match value {
        Yaml::List(list) => list.is_empty(),
        Yaml::Map(map) => map.is_empty(),
        _ => true,
    };
    empty || (depth(value) <= 2 && used + flow(value).chars().count() <= WIDTH)
}

/// The entries of a map, one for each line, `indent` spaces in; the first line starts with `first` instead, as
/// the first entry of a map in a list does after its dash.
fn block_map(map: &[(String, Yaml)], indent: usize, first: &str, text: &mut String) {
    for (index, (key, value)) in map.iter().enumerate() {
        let lead = if index == 0 {
            first.to_owned()
        } else {
            " ".repeat(indent)
        };
        let key = scalar(key);
        if fits(value, indent + key.chars().count() + 2) {
            let _ = writeln!(text, "{lead}{key}: {}", flow(value));
        } else {
            let _ = writeln!(text, "{lead}{key}:");
            block(value, indent + 2, text);
        }
    }
}

/// A map or a list that does not fit on a line, `indent` spaces in.
fn block(value: &Yaml, indent: usize, text: &mut String) {
    let spaces = " ".repeat(indent);
    match value {
        Yaml::Map(map) => block_map(map, indent, &spaces, text),
        Yaml::List(list) => {
            for entry in list {
                match entry {
                    Yaml::Map(map) if !fits(entry, indent + 2) => {
                        block_map(map, indent + 2, &format!("{spaces}- "), text);
                    }
                    _ => {
                        let _ = writeln!(text, "{spaces}- {}", flow(entry));
                    }
                }
            }
        }
        scalar => {
            let _ = writeln!(text, "{spaces}{}", flow(scalar));
        }
    }
}

/// A document: the comment, each line after `# `, then the sections with an empty line between them.
pub fn document(comment: &str, sections: &[(String, Yaml)]) -> String {
    let mut text = String::new();
    for line in comment.lines() {
        let _ = writeln!(text, "{}", format!("# {line}").trim_end());
    }
    for (index, section) in sections.iter().enumerate() {
        if index > 0 && depth(&sections[index - 1].1) + depth(&section.1) > 0 {
            text.push('\n');
        }
        block_map(std::slice::from_ref(section), 0, "", &mut text);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_quoted_unless_it_is_plainly_a_text() {
        for text in ["Sam", "Bajki/Strażak Sam/01.mp3", "core.next", "a-b_c"] {
            assert_eq!(scalar(text), text);
        }
        for (text, written) in [
            ("", "\"\""),
            ("no", "\"no\""),
            ("True", "\"True\""),
            ("2000", "\"2000\""),
            ("8x4", "\"8x4\""),
            ("a: b", "\"a: b\""),
            ("a #b", "\"a #b\""),
            ("a - b", "\"a - b\""),
            ("two\nlines", "\"two\\nlines\""),
            ("say \"hi\"", "\"say \\\"hi\\\"\""),
            ("🚒", "\"🚒\""),
            (" a", "\" a\""),
            ("a ", "\"a \""),
            ("http://radio.example/live", "\"http://radio.example/live\""),
        ] {
            assert_eq!(scalar(text), written);
        }
    }

    #[test]
    fn a_small_map_is_on_one_line_and_a_large_one_on_many() {
        let small = map([
            ("order", 10.into()),
            (
                "item",
                map([("source", "files".into()), ("path", "a.mp3".into())]),
            ),
        ]);
        let list = Yaml::List(vec![
            map([("key", "one".into()), ("name", "x".repeat(120).into())]),
            map([("key", "two".into())]),
        ]);
        let sections = vec![
            ("schema".to_owned(), 1.into()),
            (
                "screens".to_owned(),
                map([("home", map([("placements", map([("a", small)]))]))]),
            ),
            ("empty".to_owned(), Yaml::Map(Vec::new())),
            ("list".to_owned(), list),
        ];
        let long = "x".repeat(120);
        assert_eq!(
            document("One.\n\nTwo.", &sections),
            format!(
                "# One.\n#\n# Two.\nschema: 1\n\nscreens:\n  home:\n    placements:\n      \
                 a: {{ order: 10, item: {{ source: files, path: a.mp3 }} }}\n\nempty: {{}}\n\nlist:\n  \
                 - key: one\n    name: {long}\n  - {{ key: two }}\n"
            )
        );
    }
}
