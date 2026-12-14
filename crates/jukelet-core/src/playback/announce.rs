//! The announcement service of the core: which announcement plays on an output, in which way, and how what it
//! interrupted plays again (ADR 0021). [`crate::announce`] describes it for the core's users.

use super::{Attached, Ended, Ending, Playback, Session, SessionState, Told};
use crate::announce::{HEARD_AT_MOST, RESTORE_TRIES, Request, Strategies, Strategy, Unspoken};
use crate::{Effect, Event, Output, PlayId, STARTING_TIMEOUT, SurfaceId, Transport};
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::playback::resolve;

/// An announcement that waits for its output.
#[derive(Debug, Clone)]
pub(super) struct Waiting {
    request: Request,
    /// Milliseconds since it was asked for.
    age: u64,
}

impl Waiting {
    pub(super) fn surface(&self) -> Option<SurfaceId> {
        self.request.surface
    }
}

/// The announcement that plays on an output.
#[derive(Debug, Clone)]
pub(super) struct Active {
    /// The clip's request number.
    play: PlayId,
    request: Request,
    strategy: Strategy,
    /// Whether the output said that it plays the clip.
    heard: bool,
    /// Milliseconds since it was handed to the output, until it was heard, and then since it was heard.
    waited: u64,
    /// Where the session it replaced was, to play it again from there after it: `pause-resume` over a session that
    /// played. Nothing once a press played something else or stopped.
    restore: Option<u64>,
}

impl Active {
    pub(super) fn surface(&self) -> Option<SurfaceId> {
        self.request.surface
    }
}

/// The request that plays an interrupted session again, until the output makes it audible.
#[derive(Debug, Clone, Copy)]
pub(super) struct Restoring {
    play: PlayId,
    /// How many times the session was played again, this one included.
    tries: u8,
    /// Milliseconds since it was handed to the output.
    waited: u64,
    /// Where the session is played again from.
    position_ms: u64,
}

impl Restoring {
    pub(super) fn play(&self) -> PlayId {
        self.play
    }
}

impl Attached {
    /// Whether an announcement plays, waits or has a session to play again here, so that time going by matters.
    pub(super) fn announces(&self) -> bool {
        self.announcing.is_some() || !self.waiting.is_empty() || self.restoring.is_some()
    }

    /// The session an announcement interrupted is not played again: a press played something else, or stopped.
    pub(super) fn forget_restore(&mut self) {
        if let Some(active) = &mut self.announcing {
            active.restore = None;
        }
        self.restoring = None;
    }

    /// A request of Jukelet's takes the output's place: a clip the output plays as a request is over with it, and
    /// is said to be, without a stop that would end the new request.
    pub(super) fn replace_clip(&mut self, output: &ConfigKey) -> Option<Output> {
        let active = (self
            .announcing
            .take_if(|active| !active.strategy.overlays()))?;
        Some(match active.heard {
            true => Output::Event(Event::Announced {
                output: output.clone(),
            }),
            false => not_spoken(output, active.surface(), Unspoken::NotHeard),
        })
    }
}

impl Playback {
    /// The outputs on which an announcement plays now.
    pub(crate) fn speaking(&self) -> impl Iterator<Item = &ConfigKey> {
        (self.outputs.iter())
            .filter(|(_, attached)| attached.announcing.is_some())
            .map(|(output, _)| output)
    }

    /// The output makes announcements heard in these ways from now on.
    pub(crate) fn announces(&mut self, output: &ConfigKey, strategies: Strategies) {
        if let Some(attached) = self.outputs.get_mut(output) {
            attached.strategies = strategies;
        }
    }

    /// An announcement is asked for: it waits in its place, replacing one of its kind that waits, and plays if its
    /// output is free.
    pub(crate) fn announce(&mut self, request: Request) -> Vec<Output> {
        let output = request.output.clone();
        let Some(attached) = self.outputs.get_mut(&output) else {
            return vec![not_spoken(
                &output,
                request.surface,
                Unspoken::OutputUnavailable,
            )];
        };
        let mut outputs = Vec::new();
        if let Some(at) =
            (attached.waiting.iter()).position(|waiting| waiting.request.kind == request.kind)
        {
            let replaced = attached.waiting.remove(at);
            outputs.push(not_spoken(&output, replaced.surface(), Unspoken::Replaced));
        }
        let at = (attached.waiting.iter())
            .position(|waiting| waiting.request.priority < request.priority)
            .unwrap_or(attached.waiting.len());
        attached.waiting.insert(at, Waiting { request, age: 0 });
        outputs.extend(self.next_announcement(&output));
        outputs
    }

    /// Plays the first announcement that waits for `output`, if the output is free: nothing plays there of
    /// announcements, nothing is being played again after one, and no request of Jukelet's starts. One that cannot
    /// be spoken is said, and the next is tried.
    pub(super) fn next_announcement(&mut self, output: &ConfigKey) -> Vec<Output> {
        let mut outputs = Vec::new();
        loop {
            let Some(attached) = self.outputs.get_mut(output) else {
                return outputs;
            };
            let busy = attached.announcing.is_some()
                || attached.restoring.is_some()
                || attached.playing.as_ref().is_some_and(Session::starting);
            if busy || attached.waiting.is_empty() {
                return outputs;
            }
            let waiting = attached.waiting.remove(0);
            let surface = waiting.surface();
            match self.start(output, waiting.request) {
                Ok(started) => {
                    outputs.extend(started);
                    return outputs;
                }
                Err(reason) => outputs.push(not_spoken(output, surface, reason)),
            }
        }
    }

    /// Plays an announcement on a free output in the first way the output declares and what it plays allows.
    fn start(&mut self, output: &ConfigKey, request: Request) -> Result<Vec<Output>, Unspoken> {
        let attached = self
            .outputs
            .get(output)
            .ok_or(Unspoken::OutputUnavailable)?;
        // A form that needs a connection that is away is not chosen while another will do, as for an item.
        let near = self.near(&request.clip.forms);
        let plan = (resolve(&near, &attached.accepts, &self.transformers))
            .or_else(|_| resolve(&request.clip.forms, &attached.accepts, &self.transformers))
            .map_err(Unspoken::NotPlayable)?;
        let session = attached.playing.as_ref();
        let state = session.map(Session::state);
        // A session that was asked to stop is over, though the output has not said so yet.
        let stopping = session.is_some_and(|session| session.stopping);
        let no_overlap = session
            .and_then(|session| self.item(session.item()))
            .is_some_and(|item| item.policy.no_overlap);
        // What someone else plays there, or paused, is no silence, and a clip played as a request would take the output
        // from it, which Jukelet never starts again (D197): over it, only an overlay is heard.
        let foreign = session.is_none() && attached.foreign.is_some();
        let silent = !foreign && (stopping || matches!(state, None | Some(SessionState::Paused)));
        let strategies = attached.strategies;
        let strategy = (Strategy::ORDER.into_iter())
            .find(|strategy| {
                strategies.has(*strategy)
                    && !(strategy.overlays() && no_overlap)
                    && (strategy.overlays() || !foreign)
                    && (*strategy != Strategy::WhenSilent || silent)
            })
            .ok_or(Unspoken::NoStrategy)?;
        let play = PlayId(self.next_play);
        self.next_play += 1;
        let attached = self
            .outputs
            .get_mut(output)
            .ok_or(Unspoken::OutputUnavailable)?;
        let mut restore = None;
        let mut outputs = vec![Output::Event(Event::Announcing {
            output: output.clone(),
            strategy,
        })];
        let title = request.clip.title.clone();
        let effect = match strategy.overlays() {
            true => {
                if let Some(session) = &mut attached.playing
                    && state == Some(SessionState::Playing)
                    && !stopping
                {
                    session.interrupted = true;
                }
                Effect::Overlay {
                    output: output.clone(),
                    play,
                    plan,
                    title,
                    strategy,
                }
            }
            false if stopping => {
                // The clip takes the output's place, which ends the session as the stop would have.
                outputs.extend(self.end_replaced(output, None));
                Effect::PlayClip {
                    output: output.clone(),
                    play,
                    plan,
                    title,
                }
            }
            false => {
                if let Some(session) = &mut attached.playing {
                    session.detached = true;
                    if state == Some(SessionState::Playing) {
                        session.interrupted = true;
                        restore = Some(session.position_ms.unwrap_or(session.from_ms));
                    }
                }
                Effect::PlayClip {
                    output: output.clone(),
                    play,
                    plan,
                    title,
                }
            }
        };
        let attached = self
            .outputs
            .get_mut(output)
            .ok_or(Unspoken::OutputUnavailable)?;
        // A clip that takes the output's place ends a request the core ended with it; an overlay does not.
        if !strategy.overlays() {
            attached.ended = None;
        }
        attached.announcing = Some(Active {
            play,
            request,
            strategy,
            heard: false,
            waited: 0,
            restore,
        });
        outputs.push(Output::Effect(effect));
        Ok(outputs)
    }

    /// Ends a session as stopped whose request the output no longer plays as the session's: a clip replaced it, it
    /// is being played again after one (`restoring`, the request that may still start, which is remembered so that a
    /// late start of it is stopped), or it was asked to stop before a clip replaced it.
    pub(super) fn end_replaced(
        &mut self,
        output: &ConfigKey,
        restoring: Option<PlayId>,
    ) -> Vec<Output> {
        let Some(attached) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        attached.forget_restore();
        let Some(session) = attached.playing.take() else {
            return Vec::new();
        };
        let item = session.item();
        if let Some(play) = restoring {
            attached.ended = Some(Ended {
                play,
                item,
                stops: 0,
            });
        }
        self.notes.extend(session.note(true));
        if session.audible.is_some() {
            self.lived.push(super::Lived {
                output: output.clone(),
                item,
                event: crate::rules::PlaybackEvent::Stopped,
                cause: self.cause,
            });
        }
        Self::ended(&mut self.last, output, Ending::Stopped, None);
        vec![Output::Event(Event::PlaybackChanged {
            output: output.clone(),
            item,
            state: Transport::Stopped,
        })]
    }

    /// A report about an announcement's clip, or about the request that plays an interrupted session again; nothing
    /// if it is about neither.
    pub(super) fn announcement_reported(
        &mut self,
        output: &ConfigKey,
        play: PlayId,
        state: Transport,
    ) -> Option<Vec<Output>> {
        let attached = self.outputs.get_mut(output)?;
        if let Some(active) = attached
            .announcing
            .as_mut()
            .filter(|active| active.play == play)
        {
            return Some(match state {
                Transport::Transitioning => Vec::new(),
                Transport::Playing | Transport::Paused => {
                    if !active.heard {
                        active.heard = true;
                        active.waited = 0;
                    }
                    Vec::new()
                }
                Transport::Stopped => {
                    let active = attached.announcing.take()?;
                    self.finish(output, active)
                }
            });
        }
        // A clip given up that starts late is told to stop again, until it says that it stopped.
        if attached.given_up == Some(play) {
            return Some(match state {
                Transport::Playing | Transport::Paused => vec![Output::Effect(Effect::Stop {
                    output: output.clone(),
                })],
                Transport::Stopped => {
                    attached.given_up = None;
                    Vec::new()
                }
                Transport::Transitioning => Vec::new(),
            });
        }
        let restoring = attached
            .restoring
            .filter(|restoring| restoring.play == play)?;
        match state {
            Transport::Transitioning => None,
            Transport::Playing | Transport::Paused => {
                attached.restoring = None;
                let session = attached.playing.as_mut()?;
                session.interrupted = false;
                let item = session.item();
                let mut outputs = vec![Output::Event(Event::SessionRestored {
                    output: output.clone(),
                    item,
                })];
                outputs.extend(self.session_reported(output.clone(), play, state));
                outputs.extend(self.next_announcement(output));
                Some(outputs)
            }
            // It did not play: once more, or the session is left paused.
            Transport::Stopped => Some(self.restore_again(output, restoring, false)),
        }
    }

    /// An announcement is over: heard, or given up. What it interrupted plays again, or the next one plays.
    fn finish(&mut self, output: &ConfigKey, active: Active) -> Vec<Output> {
        let mut outputs = vec![Output::Event(match active.heard {
            true => Event::Announced {
                output: output.clone(),
            },
            false => Event::NotSpoken {
                output: output.clone(),
                surface: active.surface(),
                reason: Unspoken::NotHeard,
            },
        })];
        match active.restore {
            Some(position_ms) => outputs.extend(self.restore(output, position_ms, 1)),
            None => {
                if let Some(session) = (self.outputs.get_mut(output))
                    .and_then(|attached| attached.playing.as_mut())
                    .filter(|session| !session.detached)
                {
                    session.interrupted = false;
                }
                outputs.extend(self.next_announcement(output));
            }
        }
        outputs
    }

    /// Plays the interrupted session again from `position_ms`, a live stream from its start: the `tries`th time.
    fn restore(&mut self, output: &ConfigKey, position_ms: u64, tries: u8) -> Vec<Output> {
        let Some(item) = (self.outputs.get(output))
            .and_then(|attached| attached.playing.as_ref())
            .map(Session::item)
        else {
            return self.next_announcement(output);
        };
        let plan = self.item(item).and_then(|known| {
            let attached = self.outputs.get(output)?;
            let near = self.near(&known.forms);
            (resolve(&near, &attached.accepts, &self.transformers))
                .or_else(|_| resolve(&known.forms, &attached.accepts, &self.transformers))
                .ok()
        });
        let Some(plan) = plan else {
            return self.restore_failed(output, None);
        };
        let play = PlayId(self.next_play);
        self.next_play += 1;
        let Some(attached) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        let Some(session) = attached.playing.as_mut() else {
            return Vec::new();
        };
        session.play = play;
        // A new request: what the output said of the one before is not said of it, as a stream may name another song.
        session.told = Told::default();
        session.detached = false;
        session.transport = None;
        session.stopping = false;
        session.position_ms = Some(position_ms);
        let start_ms = if session.live { 0 } else { position_ms };
        attached.restoring = Some(Restoring {
            play,
            tries,
            waited: 0,
            position_ms,
        });
        vec![Output::Effect(Effect::Play {
            output: output.clone(),
            play,
            item,
            plan,
            start_ms,
            account: None,
        })]
    }

    /// The request that played the session again did not become audible: it is tried again, or the session is left
    /// paused. One that timed out is told to stop, so that it does not begin to sound later unseen.
    fn restore_again(
        &mut self,
        output: &ConfigKey,
        restoring: Restoring,
        timed_out: bool,
    ) -> Vec<Output> {
        if let Some(attached) = self.outputs.get_mut(output) {
            attached.restoring = None;
        }
        if restoring.tries < RESTORE_TRIES {
            let mut outputs = Vec::new();
            if timed_out {
                outputs.push(Output::Effect(Effect::Stop {
                    output: output.clone(),
                }));
            }
            outputs.extend(self.restore(output, restoring.position_ms, restoring.tries + 1));
            return outputs;
        }
        self.restore_failed(output, timed_out.then_some(restoring.play))
    }

    /// The session is not played again: it is left paused where it was, and going on plays it again from there. A
    /// request of it that may still start is stopped.
    fn restore_failed(&mut self, output: &ConfigKey, pending: Option<PlayId>) -> Vec<Output> {
        let mut outputs = Vec::new();
        if let Some(attached) = self.outputs.get_mut(output) {
            attached.restoring = None;
            if let Some(session) = attached.playing.as_mut() {
                session.interrupted = false;
                session.detached = true;
                session.transport = Some(Transport::Paused);
                session.audible = Some(Transport::Paused);
                let item = session.item();
                if let Some(play) = pending {
                    attached.ended = Some(Ended {
                        play,
                        item,
                        stops: 0,
                    });
                    outputs.push(Output::Effect(Effect::Stop {
                        output: output.clone(),
                    }));
                }
                outputs.push(Output::Event(Event::RestoreFailed {
                    output: output.clone(),
                    item,
                }));
            }
        }
        outputs.extend(self.next_announcement(output));
        outputs
    }

    /// Plays a paused session that the output no longer holds again from where it is, as a new start; `surface`
    /// pressed for it, and is told if it cannot.
    pub(super) fn play_again(
        &mut self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
    ) -> Vec<Output> {
        let Some(session) = self.session(output) else {
            return Vec::new();
        };
        let item = session.item();
        let position_ms = session.position_ms.unwrap_or(session.from_ms);
        let plan = self.item(item).and_then(|known| {
            let attached = self.outputs.get(output)?;
            let near = self.near(&known.forms);
            (resolve(&near, &attached.accepts, &self.transformers))
                .or_else(|_| resolve(&known.forms, &attached.accepts, &self.transformers))
                .ok()
        });
        let Some(plan) = plan else {
            return vec![Output::Event(Event::PlayPauseRefused {
                surface,
                output: output.clone(),
            })];
        };
        let play = PlayId(self.next_play);
        self.next_play += 1;
        let Some(attached) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        let mut outputs: Vec<Output> = attached.replace_clip(output).into_iter().collect();
        let Some(session) = attached.playing.as_mut() else {
            return outputs;
        };
        session.play = play;
        // A new request: what the output said of the one before is not said of it, as a stream may name another song.
        session.told = Told::default();
        session.detached = false;
        session.transport = None;
        session.audible = None;
        session.waited = 0;
        session.stopping = false;
        let start_ms = if session.live { 0 } else { position_ms };
        outputs.push(Output::Effect(Effect::Play {
            output: output.clone(),
            play,
            item,
            plan,
            start_ms,
            account: None,
        }));
        outputs
    }

    /// Time went by: announcements that waited too long are dropped, a clip that is not heard within
    /// [`STARTING_TIMEOUT`] or heard longer than [`HEARD_AT_MOST`] is over, and a restore that is not audible within
    /// [`STARTING_TIMEOUT`] is tried again.
    pub(super) fn pass_announcements(&mut self, millis: u32) -> Vec<Output> {
        let millis = u64::from(millis);
        let timeout = STARTING_TIMEOUT.as_millis() as u64;
        let heard_at_most = HEARD_AT_MOST.as_millis() as u64;
        let mut outputs = Vec::new();
        let announcing: Vec<ConfigKey> = (self.outputs.iter())
            .filter(|(_, attached)| attached.announces())
            .map(|(output, _)| output.clone())
            .collect();
        for output in announcing {
            let Some(attached) = self.outputs.get_mut(&output) else {
                continue;
            };
            let mut late = Vec::new();
            attached.waiting.retain_mut(|waiting| {
                waiting.age = waiting.age.saturating_add(millis);
                let kept = waiting.age <= waiting.request.within_ms;
                if !kept {
                    late.push(waiting.surface());
                }
                kept
            });
            outputs.extend(
                (late.into_iter()).map(|surface| not_spoken(&output, surface, Unspoken::TooLate)),
            );
            // A restore that the clip's end starts below has had none of this time.
            let restored_before = attached.restoring.is_some();
            if let Some(active) = &mut attached.announcing {
                active.waited = active.waited.saturating_add(millis);
                let over = match active.heard {
                    true => active.waited >= heard_at_most,
                    false => active.waited >= timeout,
                };
                if over && let Some(active) = attached.announcing.take() {
                    // A clip the output plays as a request is stopped; an overlay is the output's to end.
                    if !active.strategy.overlays() {
                        attached.given_up = Some(active.play);
                        outputs.push(Output::Effect(Effect::Stop {
                            output: output.clone(),
                        }));
                    }
                    outputs.extend(self.finish(&output, active));
                }
            }
            let Some(attached) = self.outputs.get_mut(&output) else {
                continue;
            };
            if let Some(restoring) = (attached.restoring.as_mut()).filter(|_| restored_before) {
                restoring.waited = restoring.waited.saturating_add(millis);
                if restoring.waited >= timeout {
                    let restoring = *restoring;
                    outputs.extend(self.restore_again(&output, restoring, true));
                }
            }
            outputs.extend(self.next_announcement(&output));
        }
        outputs
    }
}

fn not_spoken(output: &ConfigKey, surface: Option<SurfaceId>, reason: Unspoken) -> Output {
    Output::Event(Event::NotSpoken {
        output: output.clone(),
        surface,
        reason,
    })
}
