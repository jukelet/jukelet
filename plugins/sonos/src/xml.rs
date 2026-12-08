//! The little XML a speaker speaks: values are written escaped, and the few elements read are found by their
//! local name, ignoring namespaces and everything around them (ADR 0029).

/// Text made safe to stand inside an element or an attribute.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Text as it reads with its entities replaced. An entity that is not known is kept as it is written.
pub fn unescape(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        plain.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';').filter(|end| *end <= 10) else {
            plain.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let character = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match character {
            Some(character) => {
                plain.push(character);
                rest = &rest[end + 1..];
            }
            None => {
                plain.push('&');
                rest = &rest[1..];
            }
        }
    }
    plain.push_str(rest);
    plain
}

/// An element found in a text: its attributes as written and its content, both still escaped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Element<'a> {
    attributes: &'a str,
    pub content: &'a str,
}

impl<'a> Element<'a> {
    /// The content as text, unescaped.
    pub fn text(&self) -> String {
        unescape(self.content.trim())
    }

    /// The value of an attribute, unescaped.
    pub fn attribute(&self, name: &str) -> Option<String> {
        let mut rest = self.attributes;
        loop {
            let at = rest.find(name)?;
            let before = rest[..at].chars().next_back();
            let after = rest[at + name.len()..].trim_start();
            rest = &rest[at + name.len()..];
            if !before.is_some_and(char::is_whitespace) {
                continue;
            }
            let Some(value) = after.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let quote = value
                .chars()
                .next()
                .filter(|quote| *quote == '"' || *quote == '\'')?;
            let value = &value[1..];
            let end = value.find(quote)?;
            return Some(unescape(&value[..end]));
        }
    }
}

/// The first element with this local name, `foo` for both `<foo>` and `<s:foo>`.
pub fn find<'a>(text: &'a str, name: &str) -> Option<Element<'a>> {
    elements(text, name).next()
}

/// Every element with this local name, in order; elements inside a found one are not looked at.
pub fn elements<'a, 'n>(
    text: &'a str,
    name: &'n str,
) -> impl Iterator<Item = Element<'a>> + use<'a, 'n> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let open = rest.find('<')?;
            let tag = &rest[open + 1..];
            let close = tag.find('>')?;
            let inside = &tag[..close];
            rest = &tag[close + 1..];
            if inside.starts_with(['/', '?', '!']) {
                continue;
            }
            let full = inside
                .split(|character: char| character.is_whitespace() || character == '/')
                .next()
                .unwrap_or_default();
            let local = full.rsplit(':').next().unwrap_or_default();
            if local != name {
                continue;
            }
            let attributes = &inside[full.len()..];
            if inside.ends_with('/') {
                let attributes = &attributes[..attributes.len() - 1];
                return Some(Element {
                    attributes,
                    content: "",
                });
            }
            let end_tag = format!("</{full}>");
            let end = rest.find(&end_tag)?;
            let content = &rest[..end];
            rest = &rest[end + end_tag.len()..];
            return Some(Element {
                attributes,
                content,
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_escaped_reads_back_the_same() {
        let text = "Rock & Roll <live> \"Trójka\" o'clock";
        assert_eq!(unescape(&escape(text)), text);
        assert_eq!(
            unescape("&#65;&#x42;&#X43; &unknown; & alone"),
            "ABC &unknown; & alone"
        );
    }

    #[test]
    fn elements_are_found_by_their_local_name() {
        let reply = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <u:GetVolumeResponse xmlns:u="urn:schemas-upnp-org:service:RenderingControl:1">
            <CurrentVolume>30</CurrentVolume></u:GetVolumeResponse></s:Body></s:Envelope>"#;
        assert_eq!(find(reply, "CurrentVolume").unwrap().text(), "30");
        assert!(find(reply, "Volume").is_none());
        assert!(
            find(reply, "GetVolumeResponse")
                .unwrap()
                .content
                .contains("30")
        );
    }

    #[test]
    fn attributes_are_read_from_an_element() {
        let event = r#"<Event><InstanceID val="0"><TransportState val="PLAYING"/><CurrentTrackMetaData val="&lt;DIDL-Lite&gt;"/></InstanceID></Event>"#;
        let state = find(event, "TransportState").unwrap();
        assert_eq!(state.attribute("val").as_deref(), Some("PLAYING"));
        assert_eq!(state.content, "");
        assert_eq!(
            find(event, "CurrentTrackMetaData")
                .unwrap()
                .attribute("val")
                .as_deref(),
            Some("<DIDL-Lite>")
        );
        assert_eq!(state.attribute("value"), None);
    }

    #[test]
    fn every_element_of_a_name_is_listed() {
        let groups = r#"<ZoneGroups><ZoneGroup Coordinator="A"><ZoneGroupMember UUID="A" ZoneName="Speaker A"/>
            <ZoneGroupMember UUID="B" ZoneName="Kuchnia"/></ZoneGroup><ZoneGroup Coordinator="C">
            <ZoneGroupMember UUID="C" ZoneName='Pokój'/></ZoneGroup></ZoneGroups>"#;
        let names: Vec<String> = elements(groups, "ZoneGroupMember")
            .filter_map(|member| member.attribute("ZoneName"))
            .collect();
        assert_eq!(names, ["Speaker A", "Kuchnia", "Pokój"]);
    }
}
