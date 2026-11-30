//! Playback: which output plays what, and how a play request becomes an effect (ADR 0015).
//!
//! The core records only what it started itself (invariant 10). Sessions with an owner, queues, progress and
//! takeover arrive with profiles and ADR 0014; for now an output plays at most one item and a new request
//! replaces it.

use crate::{Effect, Event, Output, PlayId, Refusal, SurfaceId, Transport};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::playback::{Accepts, Transformer, resolve};
use jukelet_domain::tile::Live;

#[derive(Debug, Clone)]
pub(crate) struct Playback {
    items: BTreeMap<ItemId, Item>,
    default_output: ConfigKey,
    transformers: Vec<Transformer>,
    outputs: BTreeMap<ConfigKey, Attached>,
    /// The number of the next play request.
    next_play: u64,
}

/// An attached output.
#[derive(Debug, Clone)]
struct Attached {
    accepts: Accepts,
    /// The request Jukelet last gave this output, until the output reports that it stopped.
    playing: Option<Current>,
}

#[derive(Debug, Clone, Copy)]
struct Current {
    play: PlayId,
    item: ItemId,
    /// The last transport the output reported for the request; nothing before its first report.
    transport: Option<Transport>,
}

impl Playback {
    pub(crate) fn new(
        items: Vec<Item>,
        default_output: ConfigKey,
        transformers: Vec<Transformer>,
    ) -> Self {
        Self {
            items: items.into_iter().map(|item| (item.id, item)).collect(),
            default_output,
            transformers,
            outputs: BTreeMap::new(),
            next_play: 1,
        }
    }

    /// The items, the output that presses play on, and the transformers changed. The outputs stay attached
    /// and go on playing what they play.
    pub(crate) fn set(
        &mut self,
        items: Vec<Item>,
        default_output: ConfigKey,
        transformers: Vec<Transformer>,
    ) {
        self.items = items.into_iter().map(|item| (item.id, item)).collect();
        self.default_output = default_output;
        self.transformers = transformers;
    }

    /// An output that attaches again starts with nothing playing: what it did meanwhile was not Jukelet's.
    pub(crate) fn attach(&mut self, output: ConfigKey, accepts: Accepts) -> Vec<Output> {
        self.outputs.insert(
            output.clone(),
            Attached {
                accepts,
                playing: None,
            },
        );
        vec![Output::Event(Event::OutputAttached { output })]
    }

    pub(crate) fn detach(&mut self, output: &ConfigKey) -> Vec<Output> {
        match self.outputs.remove(output) {
            Some(_) => vec![Output::Event(Event::OutputDetached {
                output: output.clone(),
            })],
            None => Vec::new(),
        }
    }

    /// A press on `surface` asked for `item`. Either the output is told to play it, or the press is refused
    /// with the reason.
    pub(crate) fn play(&mut self, surface: SurfaceId, item: ItemId) -> Vec<Output> {
        let refuse = |reason| {
            vec![Output::Event(Event::PlayRefused {
                surface,
                item,
                reason,
            })]
        };
        let Some(known) = self.items.get(&item) else {
            return refuse(Refusal::UnknownItem);
        };
        let output = self.default_output.clone();
        let Some(attached) = self.outputs.get_mut(&output) else {
            return refuse(Refusal::OutputUnavailable { output });
        };
        let plan = match resolve(&known.forms, &attached.accepts, &self.transformers) {
            Ok(plan) => plan,
            Err(reason) => return refuse(Refusal::NotPlayable(reason)),
        };
        let play = PlayId(self.next_play);
        self.next_play += 1;
        attached.playing = Some(Current {
            play,
            item,
            transport: None,
        });
        vec![
            Output::Event(Event::PlayRequested {
                surface,
                output: output.clone(),
                item,
            }),
            Output::Effect(Effect::Play {
                output,
                play,
                item,
                plan,
            }),
        ]
    }

    /// Asks the output to stop. Nothing is recorded as stopped here: the output says when it has stopped, as
    /// it does when an item ends by itself. An output that plays nothing of Jukelet's is left alone.
    pub(crate) fn stop(&mut self, output: ConfigKey) -> Vec<Output> {
        match self.outputs.get(&output) {
            Some(attached) if attached.playing.is_some() => {
                vec![Output::Effect(Effect::Stop { output })]
            }
            _ => Vec::new(),
        }
    }

    /// The output reports the transport of a play request. Only a report about the output's current request
    /// counts: one about a request that was replaced, or from an output that plays nothing of Jukelet's, is not
    /// recorded.
    pub(crate) fn transport_changed(
        &mut self,
        output: ConfigKey,
        play: PlayId,
        state: Transport,
    ) -> Vec<Output> {
        let Some(attached) = self.outputs.get_mut(&output) else {
            return Vec::new();
        };
        let Some(current) = &mut attached.playing else {
            return Vec::new();
        };
        if play != current.play {
            return Vec::new();
        }
        let item = current.item;
        current.transport = Some(state);
        if state == Transport::Stopped {
            attached.playing = None;
        }
        vec![Output::Event(Event::PlaybackChanged {
            output,
            item,
            state,
        })]
    }

    /// The title of an item the node knows.
    pub(crate) fn title(&self, item: ItemId) -> Option<&str> {
        self.items.get(&item).map(|item| item.title.as_str())
    }

    /// How a tile that shows `item` should look, given what the default output plays.
    pub(crate) fn live(&self, item: ItemId) -> Live {
        let current = self
            .outputs
            .get(&self.default_output)
            .and_then(|attached| attached.playing);
        match current {
            Some(current) if current.item == item => match current.transport {
                None | Some(Transport::Transitioning) => Live::Starting,
                Some(Transport::Playing) => Live::Playing,
                Some(Transport::Paused) => Live::Paused,
                Some(Transport::Stopped) => Live::Idle,
            },
            _ => Live::Idle,
        }
    }
}
