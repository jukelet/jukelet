//! The commands that change the configuration one thing at a time, and the queries an assistant reads before them
//! (F-MCP-3, F-SCR-4, D550 of the plan of 0.6).
//!
//! Each command is made into the edits of `config.change` against the configuration as written
//! ([`crate::config::commands`]) and goes the way `config.change` goes: the caller's permission for every section the
//! edits change, the audit trail, a step of the history made by the caller, the configuration validated as a whole,
//! and the household's documents edited in place. With `dry-run` the edits are checked the same way, short of the
//! node applying them, and nothing is written.

use super::Node;
use super::api::no_configuration_files;
use super::{Author, Configuration};
use crate::audit;
use crate::caller::Caller;
use crate::config::commands::{self, Compiled, Context, Layered, Written};
use jukelet_api::Operation;
use jukelet_api::behaviour::{ClearBehaviour, SetBehaviour};
use jukelet_api::config::{Change, Edited, StepKind};
use jukelet_api::error::Error;
use jukelet_api::screen::{
    CreateScreen, GetScreen, ListScreens, RemoveScreen, ScreenDetails, ScreenList, UpdateScreen,
};
use jukelet_api::tile::{
    AddTile, BindTile, HideTile, MoveTile, RemoveTile, ShowTile, UnbindTile, UpdateTile,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::layout::{Grid, Position};

/// What every command that changes the configuration one thing at a time takes besides what it changes.
struct Asked<'a> {
    dry_run: bool,
    session: &'a Option<String>,
    description: &'a Option<String>,
}

macro_rules! asked {
    ($command:expr) => {
        Asked {
            dry_run: $command.dry_run,
            session: &$command.session,
            description: &$command.description,
        }
    };
}

impl Node {
    /// The configuration as its layers write it, merged, and what is below the household's documents.
    fn written(&mut self) -> Result<Layered, Error> {
        if self.configuration.is_none() {
            return Err(no_configuration_files());
        }
        self.with_configuration(|configuration: &mut Box<dyn Configuration>, node| {
            configuration.written(node)
        })
    }

    /// Where the node knows an item to be at its source, and which keys of a screen's grids the slots of its template
    /// take.
    fn known_item(&self, item: ItemId) -> Option<(String, String)> {
        (self.placed_at(item))
            .or_else(|| self.entries_at.get(&item).cloned())
            .map(|(source, path)| (source.to_string(), path))
    }

    fn slot_takes(&self, screen: &str, grid: Grid, position: Position) -> bool {
        let Ok(key) = screen.parse::<ConfigKey>() else {
            return false;
        };
        let Some(index) = grid.index(position) else {
            return false;
        };
        (self.config.screens.get(&key)).is_some_and(|screen| screen.slots_on(grid).takes(index))
    }

    /// Makes a command that `compile` makes into edits, as `config.change` makes its own, or with `dry-run` says
    /// what it would change.
    fn edit<O: Operation>(
        &mut self,
        caller: &Caller,
        asked: Asked,
        compile: impl FnOnce(&Written, &Context) -> Result<Compiled, Error>,
    ) -> Result<Edited, Error> {
        crate::permissions::check::<O>(caller, None)?;
        let written = self.written()?;
        let item = |item: ItemId| self.known_item(item);
        let slot_takes =
            |screen: &str, grid: Grid, position: Position| self.slot_takes(screen, grid, position);
        let context = Context {
            item: &item,
            slot_takes: &slot_takes,
            below: &written.below,
        };
        let Compiled { key, edits } = compile(&written.merged, &context)?;
        crate::permissions::may_edit(caller, &edits, self.private_for(caller))?;
        let answer = |made: bool, step: Option<String>, patch: String| Edited {
            key: key.clone(),
            made,
            step,
            edits: edits.clone(),
            patch,
        };
        if asked.dry_run {
            let patch = match edits.is_empty() {
                true => String::new(),
                false => self.with_configuration(|configuration, node| {
                    configuration.preview(node, &edits)
                })?,
            };
            return Ok(answer(false, None, patch));
        }
        if edits.is_empty() {
            return Ok(answer(true, None, String::new()));
        }
        let change = Change {
            edits: edits.clone(),
            session: asked.session.clone(),
            description: asked
                .description
                .clone()
                .or_else(|| Some(format!("{} {key}", O::NAME))),
        };
        let author = Author {
            who: Some(audit::who(caller)),
            how: StepKind::Change,
            session: change.session.clone(),
            description: change.description.clone(),
        };
        let mut stepped = None;
        self.config_traced(caller, audit::changed(&change), |node| {
            stepped = node.with_configuration(|configuration, node| {
                configuration.change(node, &change, author)
            })?;
            Ok(())
        })?;
        Ok(match stepped {
            Some(stepped) => answer(true, Some(stepped.id), stepped.patch),
            None => answer(true, None, String::new()),
        })
    }

    /// `screen.list`.
    pub fn screen_list(
        &mut self,
        caller: &Caller,
        query: &ListScreens,
    ) -> Result<ScreenList, Error> {
        crate::permissions::check::<ListScreens>(caller, None)?;
        let ListScreens {} = query;
        Ok(commands::list_screens(&self.written()?.merged))
    }

    /// `screen.get`.
    pub fn screen_get(
        &mut self,
        caller: &Caller,
        query: &GetScreen,
    ) -> Result<ScreenDetails, Error> {
        crate::permissions::check::<GetScreen>(caller, None)?;
        commands::screen_details(&self.written()?.merged, &query.screen.to_string())
    }

    /// `screen.create`.
    pub fn screen_create(
        &mut self,
        caller: &Caller,
        command: &CreateScreen,
    ) -> Result<Edited, Error> {
        self.edit::<CreateScreen>(caller, asked!(command), |written, context| {
            commands::create_screen(written, command, context)
        })
    }

    /// `screen.update`.
    pub fn screen_update(
        &mut self,
        caller: &Caller,
        command: &UpdateScreen,
    ) -> Result<Edited, Error> {
        self.edit::<UpdateScreen>(caller, asked!(command), |written, _| {
            commands::update_screen(written, command)
        })
    }

    /// `screen.remove`.
    pub fn screen_remove(
        &mut self,
        caller: &Caller,
        command: &RemoveScreen,
    ) -> Result<Edited, Error> {
        self.edit::<RemoveScreen>(caller, asked!(command), |written, _| {
            commands::remove_screen(written, command)
        })
    }

    /// `tile.add`.
    pub fn tile_add(&mut self, caller: &Caller, command: &AddTile) -> Result<Edited, Error> {
        self.edit::<AddTile>(caller, asked!(command), |written, context| {
            commands::add_tile(written, command, context)
        })
    }

    /// `tile.update`.
    pub fn tile_update(&mut self, caller: &Caller, command: &UpdateTile) -> Result<Edited, Error> {
        self.edit::<UpdateTile>(caller, asked!(command), |written, context| {
            commands::update_tile(written, command, context)
        })
    }

    /// `tile.move`.
    pub fn tile_move(&mut self, caller: &Caller, command: &MoveTile) -> Result<Edited, Error> {
        self.edit::<MoveTile>(caller, asked!(command), |written, context| {
            commands::move_tile(written, command, context)
        })
    }

    /// `tile.remove`.
    pub fn tile_remove(&mut self, caller: &Caller, command: &RemoveTile) -> Result<Edited, Error> {
        self.edit::<RemoveTile>(caller, asked!(command), |written, _| {
            commands::remove_tile(written, command)
        })
    }

    /// `tile.bind`.
    pub fn tile_bind(&mut self, caller: &Caller, command: &BindTile) -> Result<Edited, Error> {
        self.edit::<BindTile>(caller, asked!(command), |written, _| {
            commands::bind_tile(written, command)
        })
    }

    /// `tile.unbind`.
    pub fn tile_unbind(&mut self, caller: &Caller, command: &UnbindTile) -> Result<Edited, Error> {
        self.edit::<UnbindTile>(caller, asked!(command), |written, _| {
            commands::unbind_tile(written, command)
        })
    }

    /// `tile.hide-for`.
    pub fn tile_hide_for(&mut self, caller: &Caller, command: &HideTile) -> Result<Edited, Error> {
        self.edit::<HideTile>(caller, asked!(command), |written, _| {
            commands::hide_tile(written, command)
        })
    }

    /// `tile.show-for`.
    pub fn tile_show_for(&mut self, caller: &Caller, command: &ShowTile) -> Result<Edited, Error> {
        self.edit::<ShowTile>(caller, asked!(command), |written, _| {
            commands::show_tile(written, command)
        })
    }

    /// `behaviour.set`.
    pub fn behaviour_set(
        &mut self,
        caller: &Caller,
        command: &SetBehaviour,
    ) -> Result<Edited, Error> {
        self.edit::<SetBehaviour>(caller, asked!(command), |_, _| {
            commands::set_behaviour(&command.behaviour, &command.place(), &command.value)
        })
    }

    /// `behaviour.clear`.
    pub fn behaviour_clear(
        &mut self,
        caller: &Caller,
        command: &ClearBehaviour,
    ) -> Result<Edited, Error> {
        self.edit::<ClearBehaviour>(caller, asked!(command), |written, _| {
            commands::clear_behaviour(written, &command.behaviour, &command.place())
        })
    }
}
