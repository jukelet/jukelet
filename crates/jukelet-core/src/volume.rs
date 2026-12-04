//! Volume as in the PoC: presses summed, one call, a ceiling (requirements, section 2; F-RULE-3).
//!
//! The core knows each output's volume as the output last reported it. A press on a volume key asks the output for
//! the known volume and the press's step, within the station's ceiling, in one call. Presses that come while that
//! call is not answered yet are summed, and the sum is asked for in one more call when the answer comes, so that a
//! burst of presses is two calls at most and never jumps past what the presses add up to.
//!
//! Each output has the ceiling of the station that plays on it: its active profile's, or the `volume.max` of a rule
//! that binds the station where that is lower (ADR 0009); an output that no station plays on has none to step to. A
//! ceiling that comes down below the volume does not lower it (F-RULE-3): the keys only stop going up. The ceiling applies to the station's surfaces only; whoever sets the volume elsewhere is not held to it. A press
//! that would raise a volume at or above the ceiling changes nothing, and neither does one that would lower a volume
//! at 0, nor one on an output whose volume is not known: the key is marked as refused (F-RULE-5).
//!
//! An announcement is heard no louder than a press on the station could make what plays: while one plays on an output
//! whose volume is above the ceiling when it begins, the output is asked for the ceiling, and afterwards for the volume
//! it had, unless the volume was changed meanwhile, by a key, a `volume.set` or elsewhere to one outside the way down,
//! which then stays.

use crate::{Effect, Event, Output, SurfaceId};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;
use jukelet_domain::id::ConfigKey;

/// How long an output may take to report the volume it was asked for before the core takes the call for lost and
/// asks for what was pressed meanwhile from the volume it knows.
pub const VOLUME_ANSWER: Duration = Duration::from_secs(3);

/// The highest volume there is, in per cent.
pub const LOUDEST: u8 = 100;

/// Why a press on a volume key changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeRefusal {
    /// The output has not reported its volume, or has none to set.
    Unknown,
    /// The press would raise the volume, which is at the station's ceiling or above it.
    Ceiling,
    /// The press would lower the volume, which is at 0.
    Silent,
    /// The output is not attached.
    OutputUnavailable,
}

#[derive(Debug, Clone, Copy)]
struct Asked {
    target: u8,
    from: u8,
    waited: u64,
}

impl Asked {
    /// Whether a reported volume answers the call: the one asked for, or one on the way to it from where the call
    /// started, as an output that holds a limit of its own reports. The volume the call started from is no answer: it is
    /// a report from before.
    fn answered_by(&self, percent: u8) -> bool {
        let (low, high) = (self.from.min(self.target), self.from.max(self.target));
        percent == self.target || (percent != self.from && (low..=high).contains(&percent))
    }
}

#[derive(Debug, Clone, Default)]
struct Level {
    /// The volume the output last reported.
    known: Option<u8>,
    /// The call that waits for its answer: the volume asked for, the volume it was asked from, and how long the core has
    /// waited for it.
    asked: Option<Asked>,
    /// The steps pressed while a call was not answered.
    pending: i32,
    /// The volume the output had before an announcement lowered it to the ceiling, and the ceiling it was lowered to.
    held: Option<Held>,
}

#[derive(Debug, Clone, Copy)]
struct Held {
    /// The volume to go back to.
    was: u8,
    /// The ceiling the volume was lowered to.
    to: u8,
    /// Whether the volume was changed while the announcement played: then it stays.
    changed: bool,
}

/// The ceiling of a station's output, and the rule that sets it; none for the active profile's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ceiling {
    pub(crate) percent: u8,
    pub(crate) rule: Option<ConfigKey>,
}

#[derive(Debug, Clone)]
pub(crate) struct Volumes {
    /// The ceiling of each station's output.
    ceilings: BTreeMap<ConfigKey, Ceiling>,
    outputs: BTreeMap<ConfigKey, Level>,
    /// The outputs on which an announcement plays, each with the ceiling its volume was last checked against.
    announcing: BTreeMap<ConfigKey, u8>,
    /// What an announcement held of the outputs that detached while it did, until they attach again.
    away: BTreeMap<ConfigKey, Held>,
}

impl Volumes {
    pub(crate) fn new() -> Self {
        Self {
            ceilings: BTreeMap::new(),
            outputs: BTreeMap::new(),
            announcing: BTreeMap::new(),
            away: BTreeMap::new(),
        }
    }

    /// The ceilings of the stations' outputs, as their active profiles and the rules set them now.
    pub(crate) fn set_ceilings(&mut self, ceilings: BTreeMap<ConfigKey, Ceiling>) {
        self.ceilings = (ceilings.into_iter())
            .map(|(output, ceiling)| {
                let percent = ceiling.percent.min(LOUDEST);
                (output, Ceiling { percent, ..ceiling })
            })
            .collect();
    }

    fn ceiling(&self, output: &ConfigKey) -> u8 {
        self.ceilings
            .get(output)
            .map_or(0, |ceiling| ceiling.percent)
    }

    /// The rule that sets the ceiling of `output`; none for a profile's.
    fn ceiling_rule(&self, output: &ConfigKey) -> Option<ConfigKey> {
        self.ceilings.get(output)?.rule.clone()
    }

    /// The ceiling of `output`, if a station plays on it, and whether a press up would be refused at it: the volume the
    /// output heads for is at the ceiling or above it (F-RULE-5: the "max" badge).
    pub(crate) fn at_ceiling(&self, output: &ConfigKey) -> Option<(u8, bool)> {
        let ceiling = self.ceilings.get(output)?.percent;
        Some((
            ceiling,
            self.heading(output)
                .is_some_and(|heading| heading >= ceiling),
        ))
    }

    /// The output is no longer the station's whose presses its call and the presses summed meanwhile were: they
    /// are dropped, so that no station sets the volume of another's output with them.
    pub(crate) fn forget_call(&mut self, output: &ConfigKey) {
        if let Some(level) = self.outputs.get_mut(output) {
            level.asked = None;
            level.pending = 0;
        }
    }

    /// An output that attaches starts with its volume unknown, until it reports it.
    /// What an announcement held of it before it detached is kept, so that its volume comes back once it reports one.
    pub(crate) fn attach(&mut self, output: ConfigKey) {
        let held = self.away.remove(&output);
        self.outputs.insert(
            output,
            Level {
                held,
                ..Level::default()
            },
        );
    }

    pub(crate) fn detach(&mut self, output: &ConfigKey) {
        if let Some(held) = self.outputs.remove(output).and_then(|level| level.held) {
            self.away.insert(output.clone(), held);
        }
        self.announcing.remove(output);
    }

    /// The outputs on which an announcement played when the volumes last heard of it.
    pub(crate) fn announcing(&self) -> impl Iterator<Item = &ConfigKey> {
        self.announcing.keys()
    }

    /// An announcement plays on `output`. When it begins, and when the station's ceiling falls while it plays, a volume
    /// above the ceiling is lowered to it for as long as it plays, unless it was changed meanwhile; nothing for an output
    /// that no station plays on, or whose volume is not known.
    pub(crate) fn announced(&mut self, output: &ConfigKey) -> Vec<Output> {
        let Some(ceiling) = self.ceilings.get(output).map(|ceiling| ceiling.percent) else {
            return Vec::new();
        };
        if (self.announcing.get(output)).is_some_and(|checked| ceiling >= *checked) {
            return Vec::new();
        }
        // A volume not known yet is looked at again in the steps that follow, until the output reports it.
        let Some(heading) = self.heading(output) else {
            return Vec::new();
        };
        self.announcing.insert(output.clone(), ceiling);
        let Some(level) = self.outputs.get_mut(output).filter(|_| heading > ceiling) else {
            return Vec::new();
        };
        if level.held.is_some_and(|held| held.changed) {
            return Vec::new();
        }
        let held = level.held.get_or_insert(Held {
            was: heading,
            to: ceiling,
            changed: false,
        });
        held.to = ceiling;
        level.pending = 0;
        ask(output, level, heading, ceiling)
    }

    /// The announcement on `output` is over: the volume it was lowered from is asked for again, unless the volume was
    /// changed while it played.
    pub(crate) fn spoken(&mut self, output: &ConfigKey) -> Vec<Output> {
        self.announcing.remove(output);
        let heading = self.heading(output);
        let Some(level) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        match level.held.take() {
            Some(held) if !held.changed && heading != Some(held.was) => {
                ask(output, level, heading.unwrap_or(held.was), held.was)
            }
            _ => Vec::new(),
        }
    }

    /// The volume of `output` stepped by `by`, as pressed on `surface`. Either the output is asked for a volume, or
    /// the press is summed with others while a call is not answered, or it changes nothing and says why.
    pub(crate) fn step(
        &mut self,
        surface: Option<SurfaceId>,
        output: &ConfigKey,
        by: i8,
    ) -> Vec<Output> {
        let rule = self.ceiling_rule(output);
        let refuse = |reason| {
            let rule = (reason == VolumeRefusal::Ceiling)
                .then(|| rule.clone())
                .flatten();
            vec![Output::Event(Event::VolumeRefused {
                surface,
                output: output.clone(),
                reason,
                rule,
            })]
        };
        let ceiling = self.ceiling(output);
        let Some(level) = self.outputs.get_mut(output) else {
            return refuse(VolumeRefusal::OutputUnavailable);
        };
        let Some(known) = level.known else {
            return refuse(VolumeRefusal::Unknown);
        };
        // While a call waits for its answer, a press is summed if it goes somewhere from what the presses so far ask
        // for, and refused at once if it does not, so that its key says so as any other's.
        if let Some(asked) = level.asked {
            // Each press counts as far as it goes from where the presses so far lead, so that what a ceiling cut off
            // does not come back with a later press.
            let after =
                (i32::from(asked.target) + level.pending).clamp(0, i32::from(LOUDEST)) as u8;
            return match target(after, i32::from(by), ceiling) {
                Ok(to) => {
                    level.pending += i32::from(to) - i32::from(after);
                    if let Some(held) = &mut level.held {
                        held.changed = true;
                    }
                    Vec::new()
                }
                Err(reason) => refuse(reason),
            };
        }
        match target(known, i32::from(by), ceiling) {
            Ok(target) => {
                if let Some(held) = &mut level.held {
                    held.changed = true;
                }
                ask(output, level, known, target)
            }
            Err(reason) => refuse(reason),
        }
    }

    /// The volume `output` goes to: the one a call that waits for its answer asked for, with what was pressed meanwhile,
    /// or the one it last reported.
    pub(crate) fn heading(&self, output: &ConfigKey) -> Option<u8> {
        let level = self.outputs.get(output)?;
        match level.asked {
            Some(asked) => {
                Some((i32::from(asked.target) + level.pending).clamp(0, i32::from(LOUDEST)) as u8)
            }
            None => level.known,
        }
    }

    /// The volume of `output` set to `percent` by `volume.set` on `surface`, or to the station's ceiling where that is
    /// lower, which is said (ADR 0009). It is asked for at once, also while an earlier call waits for its answer, so
    /// that a step after it finds the output at that volume; the earlier call is answered by this one, and what was
    /// pressed meanwhile is forgotten.
    pub(crate) fn set(
        &mut self,
        surface: Option<SurfaceId>,
        output: &ConfigKey,
        percent: u8,
    ) -> Vec<Output> {
        let ceiling = self.ceiling(output);
        let rule = self.ceiling_rule(output);
        let Some(level) = self.outputs.get_mut(output) else {
            return vec![Output::Event(Event::VolumeRefused {
                surface,
                output: output.clone(),
                reason: VolumeRefusal::OutputUnavailable,
                rule: None,
            })];
        };
        let to = percent.min(ceiling).min(LOUDEST);
        // A volume asked for while an announcement holds the volume down stays after it.
        if let Some(held) = &mut level.held {
            held.changed = true;
        }
        let mut outputs = Vec::new();
        if to < percent {
            outputs.push(Output::Event(Event::VolumeCapped {
                surface,
                output: output.clone(),
                asked: percent,
                ceiling: to,
                rule,
            }));
        }
        level.pending = 0;
        // The volume the output goes from: the one an earlier call asked for, whose late answer is then no answer to
        // this call, or the one it last reported.
        let from = (level.asked.map(|asked| asked.target)).or(level.known);
        if level.asked.is_none() && level.known == Some(to) {
            return outputs;
        }
        outputs.extend(ask(output, level, from.unwrap_or(to), to));
        outputs
    }

    /// The output reports its volume. The volume a call asked for is its answer, and what was pressed meanwhile is asked
    /// for now, from it, in one call. Another volume, a change made elsewhere or a report that came late, is known from
    /// now on, and the call goes on waiting for its answer, or for [`VOLUME_ANSWER`] to pass.
    pub(crate) fn reported(&mut self, output: &ConfigKey, percent: u8) -> Vec<Output> {
        let Some(level) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        let percent = percent.min(LOUDEST);
        // While an announcement holds the volume down, a volume outside the way down, from the ceiling to the volume it
        // was lowered from, was set elsewhere and stays after it. One on that way is taken for the output going down,
        // or reporting late, whether or not the call waits: an output does not say who set its volume.
        if let Some(held) = &mut level.held
            && !(held.to..=held.was).contains(&percent)
        {
            held.changed = true;
        }
        level.known = Some(percent);
        // An output that detached while an announcement held its volume down gets it back with its first report.
        if !self.announcing.contains_key(output)
            && let Some(held) = level.held.take()
        {
            level.asked = None;
            level.pending = 0;
            return match !held.changed && percent != held.was {
                true => ask(output, level, percent, held.was),
                false => Vec::new(),
            };
        }
        match level.asked {
            Some(asked) if !asked.answered_by(percent) => Vec::new(),
            _ => {
                level.asked = None;
                self.follow(output)
            }
        }
    }

    /// The output did not take the volume it was asked for: the call is over, and what was pressed meanwhile is asked
    /// for from the volume the core knows, as after a call that was lost.
    pub(crate) fn not_set(&mut self, output: &ConfigKey) -> Vec<Output> {
        match self.outputs.get_mut(output) {
            Some(level) => {
                level.asked = None;
                self.follow(output)
            }
            None => Vec::new(),
        }
    }

    /// Whether a call waits for its answer, which the core must be told the time for.
    pub(crate) fn waits(&self) -> bool {
        self.outputs.values().any(|level| level.asked.is_some())
    }

    /// Time went by. A call not answered within [`VOLUME_ANSWER`] is taken for lost, and what was pressed meanwhile is
    /// asked for from the volume the core knows.
    pub(crate) fn pass(&mut self, millis: u32) -> Vec<Output> {
        let timeout = VOLUME_ANSWER.as_millis() as u64;
        let mut lost = Vec::new();
        for (output, level) in &mut self.outputs {
            if let Some(asked) = level.asked.as_mut() {
                asked.waited = asked.waited.saturating_add(u64::from(millis));
                if asked.waited >= timeout {
                    level.asked = None;
                    lost.push(output.clone());
                }
            }
        }
        lost.iter().flat_map(|output| self.follow(output)).collect()
    }

    /// Asks for the steps pressed while a call was not answered, if any; a sum that changes nothing is dropped.
    fn follow(&mut self, output: &ConfigKey) -> Vec<Output> {
        let ceiling = self.ceiling(output);
        let Some(level) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        let pending = core::mem::take(&mut level.pending);
        match (level.known, pending) {
            (Some(known), steps) if steps != 0 => match target(known, steps, ceiling) {
                Ok(target) => ask(output, level, known, target),
                Err(_) => Vec::new(),
            },
            _ => Vec::new(),
        }
    }
}

/// The volume a press asks for: up to the ceiling, down to 0. A press up from the ceiling or above it, or down from 0,
/// changes nothing.
fn target(known: u8, steps: i32, ceiling: u8) -> Result<u8, VolumeRefusal> {
    if steps > 0 && known >= ceiling {
        return Err(VolumeRefusal::Ceiling);
    }
    if steps < 0 && known == 0 {
        return Err(VolumeRefusal::Silent);
    }
    let upper = match steps > 0 {
        true => i32::from(ceiling),
        false => i32::from(LOUDEST),
    };
    Ok((i32::from(known) + steps).clamp(0, upper) as u8)
}

fn ask(output: &ConfigKey, level: &mut Level, from: u8, target: u8) -> Vec<Output> {
    level.asked = Some(Asked {
        target,
        from,
        waited: 0,
    });
    vec![
        Output::Event(Event::VolumeAsked {
            output: output.clone(),
            percent: target,
        }),
        Output::Effect(Effect::SetVolume {
            output: output.clone(),
            percent: target,
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_stays_between_silence_and_the_ceiling() {
        assert_eq!(target(30, 10, 70), Ok(40));
        assert_eq!(target(65, 10, 70), Ok(70));
        assert_eq!(target(70, 10, 70), Err(VolumeRefusal::Ceiling));
        // Above the ceiling, set elsewhere: up changes nothing, down lowers.
        assert_eq!(target(90, 10, 70), Err(VolumeRefusal::Ceiling));
        assert_eq!(target(90, -10, 70), Ok(80));
        assert_eq!(target(5, -10, 70), Ok(0));
        assert_eq!(target(0, -10, 70), Err(VolumeRefusal::Silent));
    }
}
