//! How bright the surfaces are (F-CS-6): a surface that nobody has pressed for a while dims, and the first
//! press on a dimmed surface only wakes it.
//!
//! The core has no clock. Time reaches it as an input that says how much has passed, and a surface counts from
//! its last press. Dimming at set hours comes with the rules and the time of day (ADR 0009, ADR 0018).

use crate::{Effect, Event, Output, SurfaceId};
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

/// How bright the surfaces of a node are to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Light {
    /// The brightness of a surface in use, in per cent.
    pub awake: u8,
    /// Whether and how a surface dims when nobody presses it.
    pub dim: Option<Dim>,
}

/// A surface that has not been pressed for this long is dimmed to this brightness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dim {
    /// Seconds without a press.
    pub after: u32,
    /// Per cent.
    pub to: u8,
}

#[derive(Debug, Clone)]
pub(crate) struct Lights {
    /// Nothing leaves every surface as bright as it is.
    light: Option<Light>,
    surfaces: BTreeMap<SurfaceId, Lit>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Lit {
    /// Milliseconds since the surface attached or was last pressed.
    idle: u64,
    dimmed: bool,
    /// The surface did not take a brightness: it stays as bright as it is and is not dimmed.
    fixed: bool,
}

impl Lights {
    pub(crate) fn new(light: Option<Light>) -> Self {
        Self {
            light,
            surfaces: BTreeMap::new(),
        }
    }

    /// The brightness of the node changed. Every surface is awake again, counts from now, and is told how
    /// bright that is. If the node no longer says how bright a surface is, one that was dimmed is made as
    /// bright as it was in use, so that it is not left dark. A surface that takes no brightness is left alone.
    pub(crate) fn set(&mut self, light: Option<Light>) -> Vec<Output> {
        if light == self.light {
            return Vec::new();
        }
        let before = core::mem::replace(&mut self.light, light);
        let mut outputs = Vec::new();
        for (&surface, lit) in &mut self.surfaces {
            lit.idle = 0;
            let dimmed = core::mem::take(&mut lit.dimmed);
            if lit.fixed {
                continue;
            }
            if dimmed {
                outputs.push(Output::Event(Event::SurfaceWoke { surface }));
            }
            match (light, before) {
                (Some(light), _) => outputs.push(brightness(surface, light.awake)),
                (None, Some(before)) if dimmed => outputs.push(brightness(surface, before.awake)),
                (None, _) => {}
            }
        }
        outputs
    }

    /// A surface that attaches is awake and is told how bright that is.
    pub(crate) fn attach(&mut self, surface: SurfaceId) -> Vec<Output> {
        self.surfaces.insert(surface, Lit::default());
        self.light
            .map_or_else(Vec::new, |light| vec![brightness(surface, light.awake)])
    }

    pub(crate) fn detach(&mut self, surface: SurfaceId) {
        self.surfaces.remove(&surface);
    }

    /// A press on a surface. If the surface was dimmed, the press wakes it and is used up: these are the
    /// outputs, and the key does nothing else. Otherwise nothing is returned and the press goes on.
    pub(crate) fn press(&mut self, surface: SurfaceId) -> Option<Vec<Output>> {
        let lit = self.surfaces.get_mut(&surface)?;
        lit.idle = 0;
        if !lit.dimmed {
            return None;
        }
        lit.dimmed = false;
        let awake = self.light.map_or(100, |light| light.awake);
        Some(vec![
            Output::Event(Event::SurfaceWoke { surface }),
            brightness(surface, awake),
        ])
    }

    /// Someone is at the surface without a press that acts now: a key is down or waits for a second press. Its time
    /// of inactivity starts again, so that it does not dim under a finger; a dimmed surface stays dimmed.
    pub(crate) fn touch(&mut self, surface: SurfaceId) {
        if let Some(lit) = self.surfaces.get_mut(&surface) {
            lit.idle = 0;
        }
    }

    /// Time went by. Surfaces that have now been left alone for long enough dim.
    pub(crate) fn pass(&mut self, millis: u32) -> Vec<Output> {
        let Some(Light { dim: Some(dim), .. }) = self.light else {
            return Vec::new();
        };
        let mut outputs = Vec::new();
        for (&surface, lit) in &mut self.surfaces {
            lit.idle = lit.idle.saturating_add(u64::from(millis));
            if !lit.dimmed && !lit.fixed && lit.idle >= u64::from(dim.after) * 1000 {
                lit.dimmed = true;
                outputs.push(Output::Event(Event::SurfaceDimmed { surface }));
                outputs.push(brightness(surface, dim.to));
            }
        }
        outputs
    }
}

impl Lights {
    /// The surface did not take a brightness. If it counted as dimmed it is awake again, without a word to
    /// it, and it is left alone from now on.
    pub(crate) fn cannot_dim(&mut self, surface: SurfaceId) -> Vec<Output> {
        let Some(lit) = self.surfaces.get_mut(&surface) else {
            return Vec::new();
        };
        lit.fixed = true;
        if core::mem::take(&mut lit.dimmed) {
            vec![Output::Event(Event::SurfaceWoke { surface })]
        } else {
            Vec::new()
        }
    }

    /// Whether a surface may dim when time goes by.
    pub(crate) fn wait(&self) -> bool {
        matches!(self.light, Some(Light { dim: Some(_), .. }))
            && self.surfaces.values().any(|lit| !lit.dimmed && !lit.fixed)
    }
}

fn brightness(surface: SurfaceId, percent: u8) -> Output {
    Output::Effect(Effect::SetBrightness { surface, percent })
}
