//! Formats the core's messages (ADR 0024, ADR 0034): a message of the core, by its key and with its values, becomes
//! the text of a language through the Fluent catalogues kept with the core.
//!
//! Every catalogue is read when the formatter is made; one the `fluent` crates cannot read in full is an error of the
//! program, which the tests catch. A message is formatted without the marks of bidirectional isolation that Fluent
//! puts around a value by default: the text is spoken, not shown beside text of another direction.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use jukelet_core::message::{Language, Message, Value, catalogue};
use std::collections::BTreeMap;

/// The core's messages in every language of their catalogues.
pub struct Messages {
    bundles: BTreeMap<Language, FluentBundle<FluentResource>>,
}

impl std::fmt::Debug for Messages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Messages")
            .field("languages", &self.bundles.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Messages {
    /// Reads the catalogue of every language of the core's messages.
    pub fn new() -> Result<Self, String> {
        let mut bundles = BTreeMap::new();
        for language in Language::ALL {
            let resource = FluentResource::try_new(catalogue(language).to_owned()).map_err(
                |(_, errors)| format!("the catalogue of '{language}' cannot be read: {errors:?}"),
            )?;
            let tag = language
                .tag()
                .parse()
                .map_err(|error| format!("'{language}' is not a language tag: {error}"))?;
            let mut bundle = FluentBundle::new_concurrent(vec![tag]);
            bundle.set_use_isolating(false);
            bundle.add_resource(resource).map_err(|errors| {
                format!("the catalogue of '{language}' names a message twice: {errors:?}")
            })?;
            bundles.insert(language, bundle);
        }
        Ok(Self { bundles })
    }

    /// The message's text in the language, or in English where the language has no such message (ADR 0024); or why
    /// there is none: a key no catalogue has, or a value the message needs and was not given.
    pub fn format(&self, language: Language, message: &Message) -> Result<String, String> {
        let key = message.key.as_str();
        let found = [language, Language::En].into_iter().find_map(|language| {
            let bundle = self.bundles.get(&language)?;
            let pattern = bundle.get_message(key)?.value()?;
            Some((bundle, pattern))
        });
        let (bundle, pattern) =
            found.ok_or_else(|| format!("the messages in '{language}' have no '{key}'"))?;
        let mut args = FluentArgs::new();
        for (name, value) in &message.values {
            let value = match value {
                Value::Number(number) => FluentValue::from(*number),
                Value::Text(text) => FluentValue::from(text.as_str()),
            };
            args.set(name.as_str(), value);
        }
        let mut errors = Vec::new();
        let text = bundle.format_pattern(pattern, Some(&args), &mut errors);
        match errors.is_empty() {
            true => Ok(text.into_owned()),
            false => Err(format!(
                "'{key}' in '{language}' cannot be said: {errors:?}"
            )),
        }
    }
}

/// The keys of the messages of the core's catalogue in a language, and the names of the values each one takes in its
/// value and its attributes, in order: what a test compares across the catalogues. A catalogue that cannot be read in
/// full is an error, with what the parser said.
pub fn keys(language: Language) -> Result<Vec<(String, Vec<String>)>, String> {
    use fluent_syntax::ast;
    let resource =
        FluentResource::try_new(catalogue(language).to_owned()).map_err(|(_, errors)| {
            format!("the catalogue of '{language}' cannot be read: {errors:?}")
        })?;
    let mut keys = Vec::new();
    for entry in resource.entries() {
        if let ast::Entry::Message(message) = entry {
            let mut names = Vec::new();
            for pattern in (message.value.iter())
                .chain(message.attributes.iter().map(|attribute| &attribute.value))
            {
                variables(pattern, &mut names);
            }
            names.sort();
            names.dedup();
            keys.push((message.id.name.to_owned(), names));
        }
    }
    keys.sort();
    Ok(keys)
}

/// The names of the variables a pattern uses: in its placeables, selectors and variants, and in the arguments of the
/// functions and terms it calls.
fn variables(pattern: &fluent_syntax::ast::Pattern<&str>, names: &mut Vec<String>) {
    use fluent_syntax::ast::{CallArguments, Expression, InlineExpression, PatternElement};
    fn arguments(found: &CallArguments<&str>, names: &mut Vec<String>) {
        for argument in &found.positional {
            inline(argument, names);
        }
        for argument in &found.named {
            inline(&argument.value, names);
        }
    }
    fn inline(found: &InlineExpression<&str>, names: &mut Vec<String>) {
        match found {
            InlineExpression::VariableReference { id } => names.push(id.name.to_owned()),
            InlineExpression::Placeable { expression: inner } => expression(inner, names),
            InlineExpression::FunctionReference {
                arguments: given, ..
            } => arguments(given, names),
            InlineExpression::TermReference {
                arguments: Some(given),
                ..
            } => arguments(given, names),
            _ => {}
        }
    }
    fn expression(found: &Expression<&str>, names: &mut Vec<String>) {
        match found {
            Expression::Inline(found) => inline(found, names),
            Expression::Select { selector, variants } => {
                inline(selector, names);
                for variant in variants {
                    variables(&variant.value, names);
                }
            }
        }
    }
    for element in &pattern.elements {
        if let PatternElement::Placeable { expression: found } = element {
            expression(found, names);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(count: i64) -> Message {
        Message::new("stories-left").with("count", Value::Number(count))
    }

    #[test]
    fn every_catalogue_has_every_message_with_the_same_values() {
        let english = keys(Language::En).unwrap();
        assert!(!english.is_empty());
        for language in Language::ALL {
            assert_eq!(
                keys(language).unwrap(),
                english,
                "the catalogue of '{language}'"
            );
        }
    }

    #[test]
    fn every_message_is_said_in_every_language() {
        let messages = Messages::new().unwrap();
        for language in Language::ALL {
            for (key, names) in keys(language).unwrap() {
                let message = (names.into_iter()).fold(Message::new(key), |message, name| {
                    let value = match name.as_str() {
                        "count" => Value::Number(3),
                        _ => Value::Text("Kołysanka".into()),
                    };
                    message.with(name, value)
                });
                let said = messages.format(language, &message).unwrap();
                assert!(!said.is_empty() && !said.contains('{'), "{said}");
            }
        }
    }

    #[test]
    fn a_number_chooses_the_plural_of_its_language() {
        let messages = Messages::new().unwrap();
        let said = |language, count| messages.format(language, &left(count)).unwrap();
        assert_eq!(
            said(Language::En, 0),
            "There are no stories left for today."
        );
        assert_eq!(said(Language::En, 1), "One story is left for today.");
        assert_eq!(said(Language::En, 2), "2 stories are left for today.");
        assert_eq!(
            said(Language::Pl, 0),
            "Na dziś nie zostało już żadnych bajek."
        );
        assert_eq!(
            said(Language::Pl, 1),
            "Na dziś została jeszcze jedna bajka."
        );
        assert_eq!(said(Language::Pl, 2), "Na dziś zostały jeszcze 2 bajki.");
        assert_eq!(said(Language::Pl, 5), "Na dziś zostało jeszcze 5 bajek.");
        assert_eq!(said(Language::Pl, 22), "Na dziś zostały jeszcze 22 bajki.");
        assert_eq!(said(Language::Pl, 12), "Na dziś zostało jeszcze 12 bajek.");
    }

    #[test]
    fn a_text_is_said_as_it_is_without_marks_around_it() {
        let messages = Messages::new().unwrap();
        let message =
            Message::new("now-playing").with("title", Value::Text("Bohemian Rhapsody".into()));
        assert_eq!(
            messages.format(Language::Pl, &message).unwrap(),
            "Teraz gra: Bohemian Rhapsody."
        );
    }

    #[test]
    fn a_message_a_language_lacks_is_said_in_english() {
        let mut messages = Messages::new().unwrap();
        let mut bundle = FluentBundle::new_concurrent(vec!["pl".parse().unwrap()]);
        bundle.set_use_isolating(false);
        let only = "limit-reached = To była ostatnia bajka na dziś.".to_owned();
        bundle
            .add_resource(FluentResource::try_new(only).unwrap())
            .unwrap();
        messages.bundles.insert(Language::Pl, bundle);
        assert_eq!(
            messages
                .format(Language::Pl, &Message::new("station-does-not-say"))
                .unwrap(),
            "This station does not say what it plays."
        );
        assert_eq!(
            messages
                .format(Language::Pl, &Message::new("limit-reached"))
                .unwrap(),
            "To była ostatnia bajka na dziś."
        );
    }

    #[test]
    fn a_missing_message_or_value_is_said_as_such() {
        let messages = Messages::new().unwrap();
        let missing = messages.format(Language::En, &Message::new("no-such-message"));
        assert_eq!(
            missing.unwrap_err(),
            "the messages in 'en' have no 'no-such-message'"
        );
        let without = messages.format(Language::En, &Message::new("stories-left"));
        assert!(
            without
                .unwrap_err()
                .contains("'stories-left' in 'en' cannot be said")
        );
    }
}
