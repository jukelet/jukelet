//! Volume as in the PoC: presses summed, one call, a ceiling (requirements, section 2; F-RULE-3).
//!
//! The core knows each output's volume as the output last reported it. A press on a volume key asks the output for
//! the known volume and the press's step, within the station's ceiling, in one call. Presses that come while that
//! call is not answered yet are summed, and the sum is asked for in one more call when the answer comes, so that a
//! burst of presses is two calls at most and never jumps past what the presses add up to.
//!
//! The ceiling applies to the station's surfaces only; whoever sets the volume elsewhere is not held to it. A press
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

#[derive(Debug, Clone, Default)]
struct Level {
    /// The volume the output last reported.
    known: Option<u8>,
    /// The volume asked for and not reported yet, and how long the core has waited for it.
    asked: Option<(u8, u64)>,
    /// The steps pressed while a call was not answered.
    pending: i32,
}

#[derive(Debug, Clone)]
pub(crate) struct Volumes {
    ceiling: u8,
    outputs: BTreeMap<ConfigKey, Level>,
}

impl Volumes {
    pub(crate) fn new(ceiling: u8) -> Self {
        Self {
            ceiling: ceiling.min(LOUDEST),
            outputs: BTreeMap::new(),
        }
    }

    pub(crate) fn set_ceiling(&mut self, ceiling: u8) {
        self.ceiling = ceiling.min(LOUDEST);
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
        let ceiling = self.ceiling;
        let Some(level) = self.outputs.get_mut(output) else {
            return refuse(VolumeRefusal::OutputUnavailable);
        };
        let Some(known) = level.known else {
            return refuse(VolumeRefusal::Unknown);
        };
        // While a call waits for its answer, a press is summed if it goes somewhere from what the presses so far ask
        // for, and refused at once if it does not, so that its key says so as any other's.
        if let Some((asked, _)) = level.asked {
            let after = (i32::from(asked) + level.pending).clamp(0, i32::from(LOUDEST)) as u8;
            if let Err(reason) = target(after, i32::from(by), ceiling) {
                return refuse(reason);
            }
            level.pending += i32::from(by);
            return Vec::new();
        }
        match target(known, i32::from(by), ceiling) {
            Ok(target) => ask(output, level, target),
            Err(reason) => refuse(reason),
        }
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
            Some((asked, _)) if asked != percent => Vec::new(),
            _ => {
                level.asked = None;
                self.follow(output)
            }
        }
    }

    /// The output did not take the volume it was asked for: the call is over, and what was pressed meanwhile with it.
    pub(crate) fn not_set(&mut self, output: &ConfigKey) {
        if let Some(level) = self.outputs.get_mut(output) {
            level.asked = None;
            level.pending = 0;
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
            if let Some((_, waited)) = level.asked.as_mut() {
                *waited = waited.saturating_add(u64::from(millis));
                if *waited >= timeout {
                    level.asked = None;
                    lost.push(output.clone());
                }
            }
        }
        lost.iter().flat_map(|output| self.follow(output)).collect()
    }

    /// Asks for the steps pressed while a call was not answered, if any; a sum that changes nothing is dropped.
    fn follow(&mut self, output: &ConfigKey) -> Vec<Output> {
        let ceiling = self.ceiling;
        let Some(level) = self.outputs.get_mut(output) else {
            return Vec::new();
        };
        let pending = core::mem::take(&mut level.pending);
        match (level.known, pending) {
            (Some(known), steps) if steps != 0 => match target(known, steps, ceiling) {
                Ok(target) => ask(output, level, target),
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

fn ask(output: &ConfigKey, level: &mut Level, target: u8) -> Vec<Output> {
    level.asked = Some((target, 0));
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
