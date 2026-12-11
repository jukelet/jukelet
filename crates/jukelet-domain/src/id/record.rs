use super::digits::{self, Unread};
use core::fmt;
use core::str::FromStr;

const NODE_PREFIX: &str = "nod_";
const NODE_DIGITS: usize = 13;
const RECORD_DIGITS: usize = 26;

/// The identifier of a node: `nod_` and 13 characters, a 64-bit value.
///
/// The host makes it at random when a node first starts with an empty state, and keeps it with the node's state, so
/// that the node keeps it for life and two nodes of a household are told apart without talking to each other
/// (F-NODE-3). Its digits are those of [`ItemId`](super::ItemId): Crockford's base 32 in lower case.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct NodeId(u64);

impl NodeId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = digits::write::<NODE_DIGITS>(u128::from(self.0));
        f.write_str(NODE_PREFIX)?;
        f.write_str(core::str::from_utf8(&text).expect("the digits are ASCII"))
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeId({self})")
    }
}

impl FromStr for NodeId {
    type Err = ParseRecordIdError;

    /// Accepts exactly what `Display` writes.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text
            .strip_prefix(NODE_PREFIX)
            .ok_or(ParseRecordIdError::Prefix)?;
        // 13 digits hold 65 bits; the first may only carry the top four of the 64.
        let value = digits::read::<NODE_DIGITS>(text, 64).map_err(ParseRecordIdError::from)?;
        Ok(Self(value as u64))
    }
}

/// What a record identifier names, written as its prefix (ADR 0020). Kinds order as their prefixes' texts do, so that
/// record identifiers of different kinds order by their texts too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecordKind {
    /// An entry of the audit trail: `aud_`.
    Audit,
    /// A change set of the configuration (ADR 0005): `chg_`.
    ChangeSet,
    /// An event: `evt_`.
    Event,
    /// An entry of a profile's history (ADR 0017): `his_`.
    History,
    /// A session (ADR 0014): `ses_`.
    Session,
}

impl RecordKind {
    const ALL: [Self; 5] = [
        Self::Audit,
        Self::ChangeSet,
        Self::Event,
        Self::History,
        Self::Session,
    ];

    /// The prefix of its identifiers.
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Session => "ses_",
            Self::History => "his_",
            Self::ChangeSet => "chg_",
            Self::Audit => "aud_",
            Self::Event => "evt_",
        }
    }
}

/// The identifier of something a node records (ADR 0020): the prefix of its [`RecordKind`] and 26 characters of a
/// 128-bit value.
///
/// The value is a hybrid logical clock value and the node that made it, most significant first: 48 bits of time in
/// milliseconds since 1970-01-01 00:00 UTC (up to the year 10889), 16 bits of a counter, and the 64 bits of the
/// [`NodeId`]. So identifiers order by their text as by their value: by kind, then by time, then by counter, then by
/// node. The node that makes them sees to it that each is after the one it made before (`jukelet-core`'s
/// `identifiers`); the time in one is close to the time it was made, but it is not the record's time, which a record
/// keeps beside it with its confidence. The digits are those of [`ItemId`](super::ItemId).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId {
    kind: RecordKind,
    value: u128,
}

impl RecordId {
    /// The largest time an identifier holds, in milliseconds since 1970: a later one is taken as this.
    pub const LAST_MS: u64 = (1 << 48) - 1;

    /// The identifier of kind `kind` at time `time_ms`, with `counter`, made by `node`.
    pub const fn new(kind: RecordKind, time_ms: u64, counter: u16, node: NodeId) -> Self {
        let time_ms = if time_ms > Self::LAST_MS {
            Self::LAST_MS
        } else {
            time_ms
        };
        Self {
            kind,
            value: (time_ms as u128) << 80 | (counter as u128) << 64 | node.0 as u128,
        }
    }

    pub const fn kind(self) -> RecordKind {
        self.kind
    }

    /// The time it holds, in milliseconds since 1970.
    pub const fn time_ms(self) -> u64 {
        (self.value >> 80) as u64
    }

    pub const fn counter(self) -> u16 {
        (self.value >> 64) as u16
    }

    /// The node that made it.
    pub const fn node(self) -> NodeId {
        NodeId(self.value as u64)
    }
}

impl fmt::Display for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = digits::write::<RECORD_DIGITS>(self.value);
        f.write_str(self.kind.prefix())?;
        f.write_str(core::str::from_utf8(&text).expect("the digits are ASCII"))
    }
}

impl fmt::Debug for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RecordId({self})")
    }
}

impl FromStr for RecordId {
    type Err = ParseRecordIdError;

    /// Accepts exactly what `Display` writes.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (kind, text) = (RecordKind::ALL.into_iter())
            .find_map(|kind| Some((kind, text.strip_prefix(kind.prefix())?)))
            .ok_or(ParseRecordIdError::Prefix)?;
        // 26 digits hold 130 bits; the first may only carry the top three of the 128.
        let value = digits::read::<RECORD_DIGITS>(text, 128).map_err(ParseRecordIdError::from)?;
        Ok(Self { kind, value })
    }
}

/// Why a text is not a node's or a record's identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseRecordIdError {
    /// It does not start with the prefix of a node or of a kind of record.
    Prefix,
    /// It does not have the number of characters after the prefix: 13 for a node, 26 for a record.
    Length,
    /// A character is not a lower-case digit of Crockford's base 32.
    Digit,
    /// The digits encode more bits than the identifier has.
    Range,
}

impl From<Unread> for ParseRecordIdError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Length => Self::Length,
            Unread::Digit => Self::Digit,
            Unread::Range => Self::Range,
        }
    }
}

impl fmt::Display for ParseRecordIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Prefix => {
                "an identifier of a node starts with 'nod_', one of a record with 'ses_', 'his_', 'chg_', 'aud_' or \
                 'evt_'"
            }
            Self::Length => {
                "an identifier of a node has 13 characters after its prefix, one of a record 26"
            }
            Self::Digit => {
                "an identifier uses the digits 0-9 and the lower-case letters except i, l, o and u"
            }
            Self::Range => {
                "the first character after the prefix is at most f for a node and at most 7 for a record"
            }
        })
    }
}

impl core::error::Error for ParseRecordIdError {}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec::Vec;

    const NODE: NodeId = NodeId(0x0123_4567_89ab_cdef);

    #[test]
    fn the_parts_come_back_and_the_text_is_fixed() {
        // 2026-12-03 12:00 UTC.
        let id = RecordId::new(RecordKind::Session, 1_796_299_200_000, 7, NODE);
        assert_eq!(id.kind(), RecordKind::Session);
        assert_eq!(id.time_ms(), 1_796_299_200_000);
        assert_eq!(id.counter(), 7);
        assert_eq!(id.node(), NODE);
        // Fixed, and computed outside this crate: stored records refer to each other by these texts.
        assert_eq!(id.to_string(), "ses_01m8xwd5g0003g28t5cy4tqkff");
        assert_eq!(NODE.to_string(), "nod_028t5cy4tqkff");
        assert_eq!(NodeId(0).to_string(), "nod_0000000000000");
        assert_eq!(NodeId(u64::MAX).to_string(), "nod_fzzzzzzzzzzzz");
    }

    #[test]
    fn a_time_beyond_the_last_is_the_last() {
        let id = RecordId::new(RecordKind::Event, u64::MAX, u16::MAX, NodeId(u64::MAX));
        assert_eq!(id.time_ms(), RecordId::LAST_MS);
        assert_eq!(id.counter(), u16::MAX);
        assert_eq!(id.to_string(), "evt_7zzzzzzzzzzzzzzzzzzzzzzzzz");
    }

    #[test]
    fn every_kind_has_its_prefix_and_text_form_round_trips() {
        for kind in RecordKind::ALL {
            for (time_ms, counter, node) in [
                (0, 0, NodeId(0)),
                (1, 1, NodeId(1)),
                (1_796_299_200_000, 65_535, NODE),
                (RecordId::LAST_MS, u16::MAX, NodeId(u64::MAX)),
            ] {
                let id = RecordId::new(kind, time_ms, counter, node);
                let text = id.to_string();
                assert!(text.starts_with(kind.prefix()), "{text}");
                assert_eq!(text.len(), 30);
                assert_eq!(text.parse(), Ok(id), "{text}");
            }
        }
        for node in [NodeId(0), NodeId(1), NODE, NodeId(u64::MAX)] {
            assert_eq!(node.to_string().parse(), Ok(node));
        }
    }

    #[test]
    fn text_order_is_time_then_counter_then_node() {
        let mut ids: Vec<RecordId> = Vec::new();
        for time_ms in [0, 1, 999, 1_000, 1_796_299_200_000, RecordId::LAST_MS] {
            for counter in [0, 1, 31, 32, u16::MAX] {
                for node in [NodeId(0), NodeId(1), NODE, NodeId(u64::MAX)] {
                    ids.push(RecordId::new(RecordKind::History, time_ms, counter, node));
                }
            }
        }
        assert!(ids.is_sorted(), "made in order of time, counter and node");
        let texts: Vec<_> = ids.iter().map(RecordId::to_string).collect();
        assert!(texts.is_sorted());
    }

    #[test]
    fn identifiers_of_different_kinds_order_as_their_texts() {
        let mut ids: Vec<RecordId> = (RecordKind::ALL.iter().rev())
            .flat_map(|kind| {
                [(RecordId::LAST_MS, NodeId(u64::MAX)), (0, NodeId(0))]
                    .map(|(time_ms, node)| RecordId::new(*kind, time_ms, 0, node))
            })
            .collect();
        ids.sort();
        let texts: Vec<_> = ids.iter().map(RecordId::to_string).collect();
        assert!(texts.is_sorted(), "{texts:?}");
        assert!(texts[0].starts_with("aud_") && texts[9].starts_with("ses_"));
    }

    #[test]
    fn other_spellings_are_refused() {
        let cases = [
            ("01m8xwd5g0003g28t5cy4tqkff", ParseRecordIdError::Prefix),
            ("rec_01m8xwd5g0003g28t5cy4tqkff", ParseRecordIdError::Prefix),
            ("SES_01m8xwd5g0003g28t5cy4tqkff", ParseRecordIdError::Prefix),
            ("ses_01m8xwd5g0003g28t5cy4tqkf", ParseRecordIdError::Length),
            (
                "ses_01m8xwd5g0003g28t5cy4tqkff0",
                ParseRecordIdError::Length,
            ),
            ("ses_01M8XWD5G0003G28T5CY4TQKFF", ParseRecordIdError::Digit),
            ("ses_01m8xwd5g0003g28t5cy4tqkfu", ParseRecordIdError::Digit),
            ("ses_81m8xwd5g0003g28t5cy4tqkff", ParseRecordIdError::Range),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<RecordId>(), Err(reason), "{text:?}");
        }
        let cases = [
            ("028t5cy4tqkff", ParseRecordIdError::Prefix),
            ("nod_028t5cy4tqkf", ParseRecordIdError::Length),
            ("nod_028t5cy4tqkffg", ParseRecordIdError::Length),
            ("nod_028t5cy4tqkfl", ParseRecordIdError::Digit),
            ("nod_g28t5cy4tqkff", ParseRecordIdError::Range),
        ];
        for (text, reason) in cases {
            assert_eq!(text.parse::<NodeId>(), Err(reason), "{text:?}");
        }
    }
}
