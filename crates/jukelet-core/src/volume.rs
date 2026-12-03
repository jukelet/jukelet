//! Volume as in the PoC: presses summed, one call, a ceiling (requirements, section 2; F-RULE-3).
//!
//! The core knows each output's volume as the output last reported it. A press on a volume key asks the output for
//! the known volume and the press's step, within the station's ceiling, in one call. Presses that come while that
//! call is not answered yet are summed, and the sum is asked for in one more call when the answer comes, so that a
//! burst of presses is two calls at most and never jumps past what the presses add up to.
//!
//! Each output has the ceiling of the station that plays on it, which its active profile sets; an output that no
//! station plays on has none to step to. The ceiling applies to the station's surfaces only; whoever sets the volume elsewhere is not held to it. A press
//! that would raise a volume at or above the ceiling changes nothing, and neither does one that would lower a volume
//! at 0, nor one on an output whose volume is not known: the key is marked as refused (F-RULE-5).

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
}

#[derive(Debug, Clone)]
pub(crate) struct Volumes {
    /// The ceiling of each station's output.
    ceilings: BTreeMap<ConfigKey, u8>,
    outputs: BTreeMap<ConfigKey, Level>,
}

impl Volumes {
    pub(crate) fn new() -> Self {
        Self {
            ceilings: BTreeMap::new(),
            outputs: BTreeMap::new(),
        }
    }

    /// The ceilings of the stations' outputs, as their active profiles set them now.
    pub(crate) fn set_ceilings(&mut self, ceilings: BTreeMap<ConfigKey, u8>) {
        self.ceilings = (ceilings.into_iter())
            .map(|(output, ceiling)| (output, ceiling.min(LOUDEST)))
            .collect();
    }

    fn ceiling(&self, output: &ConfigKey) -> u8 {
        self.ceilings.get(output).copied().unwrap_or(0)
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
    pub(crate) fn attach(&mut self, output: ConfigKey) {
        self.outputs.insert(output, Level::default());
    }

    pub(crate) fn detach(&mut self, output: &ConfigKey) {
        self.outputs.remove(output);
    }

    /// The volume of `output` stepped by `by`, as pressed on `surface`. Either the output is asked for a volume, or
    /// the press is summed with others while a call is not answered, or it changes nothing and says why.
    pub(crate) fn step(&mut self, surface: SurfaceId, output: &ConfigKey, by: i8) -> Vec<Output> {
        let refuse = |reason| {
            vec![Output::Event(Event::VolumeRefused {
                surface,
                output: output.clone(),
                reason,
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
                    Vec::new()
                }
                Err(reason) => refuse(reason),
            };
        }
        match target(known, i32::from(by), ceiling) {
            Ok(target) => ask(output, level, known, target),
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
        surface: SurfaceId,
        output: &ConfigKey,
        percent: u8,
    ) -> Vec<Output> {
        let ceiling = self.ceiling(output);
        let Some(level) = self.outputs.get_mut(output) else {
            return vec![Output::Event(Event::VolumeRefused {
                surface,
                output: output.clone(),
                reason: VolumeRefusal::OutputUnavailable,
            })];
        };
        let to = percent.min(ceiling).min(LOUDEST);
        let mut outputs = Vec::new();
        if to < percent {
            outputs.push(Output::Event(Event::VolumeCapped {
                surface,
                output: output.clone(),
                asked: percent,
                ceiling: to,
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
        level.known = Some(percent);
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
