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
use super::{Author, Configuration, Previewed};
use crate::audit;
use crate::caller::Caller;
use crate::config::commands::{self, Compiled, Context, Layered, Written};
use crate::config::withheld::profiles_named;
use jukelet_api::Operation;
use jukelet_api::behaviour::{ClearBehaviour, SetBehaviour};
use jukelet_api::collection::{
    AddToCollection, CreateCollection, MoveInCollection, RemoveCollection, RemoveFromCollection,
};
use jukelet_api::config::Edit;
use jukelet_api::config::{Change, Edited, StepKind};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::item::UpdateItem;
use jukelet_api::profile::{
    AttachScreen, CreateProfile, DetachScreen, RemoveProfile, SetHome, UpdateProfile,
};
use jukelet_api::rule::{AddRule, RemoveRule, UpdateRule};
use jukelet_api::screen::{
    CreateScreen, GetScreen, ListScreens, RemoveScreen, ScreenDetails, ScreenList, UpdateScreen,
};
use jukelet_api::tile::{
    AddTile, BindTile, HideTile, MoveTile, RemoveTile, ShowTile, UnbindTile, UpdateTile,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::layout::{Grid, Position};
use serde_json::Value;
use std::collections::BTreeSet;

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

    /// The keys of the household's profiles, of those the documents have and those the node runs, and of them those
    /// `caller` may not be told of, as `config.get` leaves them out.
    /// Whether the node runs a profile keyed `key`: one of the household's documents, or one the core makes, as the
    /// household's own profile where the documents write none.
    fn runs_profile(&self, key: &str) -> bool {
        self.config()
            .profiles
            .keys()
            .any(|profile| profile.to_string() == key)
    }

    fn profiles_for(
        &self,
        caller: &Caller,
        merged: &Written,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let (_, profiles, hidden) = self.hidden_for(caller, merged);
        (profiles, hidden)
    }

    /// Where the node knows an item to be at its source, and which keys of a screen's grids the slots of its template
    /// take.
    fn known_item(&self, item: ItemId) -> Option<(String, String)> {
        (self.placed_at(item))
            .or_else(|| self.entries_at.get(&item).cloned())
            .map(|(source, path)| (source.to_string(), path))
    }

    /// The grids of the surfaces the node has attached, each once.
    fn grids(&self) -> Vec<Grid> {
        let grids: BTreeSet<(u8, u8)> = (self.surfaces.values())
            .flat_map(|instance| instance.devices.values())
            .map(|(_, keys)| (keys.rows, keys.columns))
            .collect();
        (grids.into_iter())
            .filter_map(|(rows, columns)| Grid::new(rows, columns))
            .collect()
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

    /// What the command `name` of this module with `arguments` would do now ([`fingerprint`]), for a call that waits
    /// for a person ([`Node::target`]); none for another operation, and none where it would be refused now.
    pub(super) fn edit_target(&mut self, name: &str, arguments: &Value) -> Option<String> {
        if !COMMANDS.contains(&name) {
            return None;
        }
        let written = self.written().ok()?;
        let item = |item: ItemId| self.known_item(item);
        let slot_takes =
            |screen: &str, grid: Grid, position: Position| self.slot_takes(screen, grid, position);
        let grids = self.grids();
        // What a call does is the same for whoever asks it; a refusal is the caller's own.
        let context = Context {
            item: &item,
            slot_takes: &slot_takes,
            below: &written.below,
            as_written: &written.as_written,
            grids: &grids,
            hidden: &|_| false,
            runs: &|key| self.runs_profile(key),
        };
        let compiled = compile_named(name, arguments, &written.merged, &context)?.ok()?;
        let mut edits = compiled.edits;
        edits.extend(compiled.detached);
        edits.extend(compiled.cleanup);
        Some(fingerprint(&edits, &written.merged))
    }

    /// Makes a command that `compile` makes into edits, as `config.change` makes its own, or with `dry-run` says
    /// what it would change.
    fn edit<O: Operation>(
        &mut self,
        caller: &Caller,
        command: &impl serde::Serialize,
        asked: Asked,
        compile: impl FnOnce(&Written, &Context) -> Result<Compiled, Error>,
    ) -> Result<Edited, Error> {
        // A dry run changes nothing, so it waits for no one: what a person confirms first of a token's call is no
        // refusal of its dry run.
        match crate::permissions::check::<O>(caller, None) {
            Err(refused) if asked.dry_run && waits(&refused) => {}
            checked => checked?,
        }
        let written = self.written()?;
        // A profile the command names that the caller may not be told of is one there is not, before anything else
        // of the command is asked: what it would do with it, and what the caller may do with it, would tell of it.
        let (profiles, hidden) = self.profiles_for(caller, &written.merged);
        let mut named = BTreeSet::new();
        profiles_named(
            &serde_json::to_value(command).unwrap_or_default(),
            &mut named,
        );
        if let Some(profile) =
            (named.iter()).find(|profile| hidden.contains(*profile) || !profiles.contains(*profile))
        {
            return Err(commands::no_such_profile(profile));
        }
        let item = |item: ItemId| self.known_item(item);
        let slot_takes =
            |screen: &str, grid: Grid, position: Position| self.slot_takes(screen, grid, position);
        let grids = self.grids();
        let context = Context {
            item: &item,
            slot_takes: &slot_takes,
            below: &written.below,
            as_written: &written.as_written,
            grids: &grids,
            hidden: &|profile| hidden.contains(profile),
            runs: &|key| self.runs_profile(key),
        };
        let Compiled {
            key,
            edits: checked,
            cleanup,
            detached,
            creates,
        } = compile(&written.merged, &context)?;
        // What an edit writes under a profile's key is a profile it names, as its arguments are (a cleanup only takes a
        // reference away, which the caller does not name): one hidden from the caller is one there is not. The profile
        // a command makes is none there is yet, and its key was refused where any profile has it.
        // A key any profile has, or the node runs, is never one a command makes, whatever the command said.
        let creates = creates.filter(|key| !profiles.contains(key) && !self.runs_profile(key));
        let reached = (checked.iter()).flat_map(commands::profiles_on_path);
        if let Some(profile) = reached.into_iter().find(|profile| {
            creates.as_deref() != Some(*profile)
                && (hidden.contains(*profile) || !profiles.contains(*profile))
        }) {
            return Err(commands::no_such_profile(profile));
        }
        // The paths of the edits that only take a reference away, kept with the step for `config.undo`.
        let references: Vec<Vec<String>> = (cleanup.iter())
            .map(|edit| match edit {
                Edit::Set { path, .. } | Edit::Drop { path } => path.clone(),
            })
            .collect();
        let mut edits = checked.clone();
        edits.extend(detached.iter().cloned());
        edits.extend(cleanup);
        // A call a person approved is made only while it does what it did when it was kept for the person (D584).
        if caller.confirmed()
            && caller.confirmed_target() != Some(fingerprint(&edits, &written.merged).as_str())
        {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "'{}' would no longer do what it did when it was kept for a person, as the configuration changed \
                     since, so it was not made",
                    O::NAME
                ),
                reason: Some("changed".into()),
            });
        }
        // What the caller's grants allow, of the edits the command is made of; those that only take a reference to
        // what it removes away are not asked, as they give nothing, and a refusal of them would tell of a profile the
        // caller may not see.
        crate::permissions::may_edit_granted(caller, &checked, self.private_for(caller))?;
        // Those that detach what it removes from a mode's or a profile's list are asked as `config.change` asks them,
        // a refusal naming the list.
        for edit in &detached {
            crate::permissions::may_edit_granted(
                caller,
                core::slice::from_ref(edit),
                self.private_for(caller),
            )
            .map_err(|refused| in_the_list(&key, edit, &hidden, refused))?;
        }
        let folder = (self.configuration.as_ref()).and_then(|configuration| configuration.folder());
        let assistant = self.for_assistant;
        let answer = |made: bool, step: Option<String>, patch: String, shows_withheld: bool| {
            let named = named_by(&edits, &written.merged);
            let (patch, patch_withheld, profiles) = shown_patch(patch, named, &profiles, &hidden);
            // An edit that reaches a map by profile that holds a hidden profile's entry may rewrite lines that show its
            // key, and a line the patch rewrites elsewhere may be one such an entry is written on, in flow style:
            // judged by where the edits write and where the entries are written, never by the patch's words.
            let (patch, patch_withheld) =
                match shows_withheld || reaches_hidden_entries(&edits, &written.merged, &hidden) {
                    true => (String::new(), true),
                    false => (patch, patch_withheld),
                };
            let patch = documents_withheld(patch, &hidden, folder.as_deref());
            // A line that holds what can grant access, as an address with a password, withholds the patch: a line of
            // a document is not scrubbed in place, as what it says around the address is the household's.
            let (patch, patch_withheld) = match grants_access_in(&patch) {
                true => (String::new(), true),
                false => (patch, patch_withheld),
            };
            let (withheld, shown): (Vec<&Edit>, Vec<&Edit>) = (edits.iter()).partition(|edit| {
                names_hidden(edit, &hidden)
                    || matches!(edit, Edit::Set { path, value }
                        if crate::config::withheld::grants_access(path, value))
            });
            Edited {
                key: key.clone(),
                made,
                step,
                edits: shown.into_iter().cloned().collect(),
                edits_withheld: u32::try_from(withheld.len()).unwrap_or(u32::MAX),
                patch,
                patch_withheld,
                profiles,
                judged_for_assistant: assistant,
            }
        };
        if asked.dry_run {
            let previewed = match edits.is_empty() {
                true => Previewed {
                    patch: String::new(),
                    shows_withheld: false,
                },
                false => self.previewed(caller, &edits)?,
            };
            return Ok(answer(
                false,
                None,
                previewed.patch,
                previewed.shows_withheld,
            ));
        }
        // What a person confirms first of a token's call: an edit outside the screens, and a key made to do what
        // only a person lets a token do.
        crate::permissions::edits_confirmed(caller, &checked)?;
        for edit in &detached {
            crate::permissions::edits_confirmed(caller, core::slice::from_ref(edit))
                .map_err(|refused| in_the_list(&key, edit, &hidden, refused))?;
        }
        if caller.token().is_some()
            && !caller.confirmed()
            && let Some(action) = guarded_action(&edits, &written.merged)
        {
            return Err(crate::permissions::confirmation_needed(&format!(
                "a key that does '{action}'"
            )));
        }
        if edits.is_empty() {
            return Ok(answer(true, None, String::new(), false));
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
            references,
        };
        let mut stepped = None;
        self.config_traced(caller, audit::changed(&change), |node| {
            stepped = node.with_configuration(|configuration, node| {
                configuration.change(node, &change, author)
            })?;
            Ok(())
        })?;
        Ok(match stepped {
            Some(stepped) => answer(
                true,
                Some(stepped.id),
                stepped.patch,
                stepped.shows_withheld,
            ),
            None => answer(true, None, String::new(), false),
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
        let written = self.written()?;
        let (_, hidden) = self.profiles_for(caller, &written.merged);
        // As `config.get` shows the configuration: what can grant access, as a password in an address, left out, and
        // a hidden profile's key read `private` where a value names it.
        let mut shown = written.merged.clone();
        crate::config::withheld::withhold(&mut shown, &hidden, &mut Vec::new());
        commands::screen_details(&shown, &query.screen.to_string(), &|profile| {
            hidden.contains(profile)
        })
    }

    /// `screen.create`.
    pub fn screen_create(
        &mut self,
        caller: &Caller,
        command: &CreateScreen,
    ) -> Result<Edited, Error> {
        self.edit::<CreateScreen>(caller, command, asked!(command), |written, context| {
            commands::create_screen(written, command, context)
        })
    }

    /// `screen.update`.
    pub fn screen_update(
        &mut self,
        caller: &Caller,
        command: &UpdateScreen,
    ) -> Result<Edited, Error> {
        self.edit::<UpdateScreen>(caller, command, asked!(command), |written, context| {
            commands::update_screen(written, command, context)
        })
    }

    /// `screen.remove`.
    pub fn screen_remove(
        &mut self,
        caller: &Caller,
        command: &RemoveScreen,
    ) -> Result<Edited, Error> {
        self.edit::<RemoveScreen>(caller, command, asked!(command), |written, context| {
            commands::remove_screen(written, command, context)
        })
    }

    /// `tile.add`.
    pub fn tile_add(&mut self, caller: &Caller, command: &AddTile) -> Result<Edited, Error> {
        self.edit::<AddTile>(caller, command, asked!(command), |written, context| {
            commands::add_tile(written, command, context)
        })
    }

    /// `tile.update`.
    pub fn tile_update(&mut self, caller: &Caller, command: &UpdateTile) -> Result<Edited, Error> {
        self.edit::<UpdateTile>(caller, command, asked!(command), |written, context| {
            commands::update_tile(written, command, context)
        })
    }

    /// `tile.move`.
    pub fn tile_move(&mut self, caller: &Caller, command: &MoveTile) -> Result<Edited, Error> {
        self.edit::<MoveTile>(caller, command, asked!(command), |written, context| {
            commands::move_tile(written, command, context)
        })
    }

    /// `tile.remove`.
    pub fn tile_remove(&mut self, caller: &Caller, command: &RemoveTile) -> Result<Edited, Error> {
        self.edit::<RemoveTile>(caller, command, asked!(command), |written, _| {
            commands::remove_tile(written, command)
        })
    }

    /// `tile.bind`.
    pub fn tile_bind(&mut self, caller: &Caller, command: &BindTile) -> Result<Edited, Error> {
        self.edit::<BindTile>(caller, command, asked!(command), |written, _| {
            commands::bind_tile(written, command)
        })
    }

    /// `tile.unbind`.
    pub fn tile_unbind(&mut self, caller: &Caller, command: &UnbindTile) -> Result<Edited, Error> {
        self.edit::<UnbindTile>(caller, command, asked!(command), |written, _| {
            commands::unbind_tile(written, command)
        })
    }

    /// `tile.hide-for`.
    pub fn tile_hide_for(&mut self, caller: &Caller, command: &HideTile) -> Result<Edited, Error> {
        self.edit::<HideTile>(caller, command, asked!(command), |written, _| {
            commands::hide_tile(written, command)
        })
    }

    /// `tile.show-for`.
    pub fn tile_show_for(&mut self, caller: &Caller, command: &ShowTile) -> Result<Edited, Error> {
        self.edit::<ShowTile>(caller, command, asked!(command), |written, _| {
            commands::show_tile(written, command)
        })
    }

    /// `behaviour.set`.
    pub fn behaviour_set(
        &mut self,
        caller: &Caller,
        command: &SetBehaviour,
    ) -> Result<Edited, Error> {
        let known = self.knows_behaviour(&command.behaviour);
        self.edit::<SetBehaviour>(caller, command, asked!(command), |written, context| {
            if !known {
                return Err(commands::no_such_behaviour(&command.behaviour));
            }
            commands::set_behaviour(
                written,
                &command.behaviour,
                &command.place(),
                &command.value,
                context,
            )
        })
    }

    /// `behaviour.clear`.
    pub fn behaviour_clear(
        &mut self,
        caller: &Caller,
        command: &ClearBehaviour,
    ) -> Result<Edited, Error> {
        let known = self.knows_behaviour(&command.behaviour);
        self.edit::<ClearBehaviour>(caller, command, asked!(command), |written, _| {
            if !known {
                return Err(commands::no_such_behaviour(&command.behaviour));
            }
            commands::clear_behaviour(written, &command.behaviour, &command.place())
        })
    }

    /// `profile.create`. The key it is given names no profile yet, so it is not asked as one the caller names: a key
    /// any profile has is refused as taken, alike for every profile (D670).
    pub fn profile_create(
        &mut self,
        caller: &Caller,
        command: &CreateProfile,
    ) -> Result<Edited, Error> {
        let named = CreateProfile {
            profile: None,
            ..command.clone()
        };
        self.edit::<CreateProfile>(caller, &named, asked!(command), |written, context| {
            commands::create_profile(written, command, context)
        })
    }

    /// `profile.update`.
    pub fn profile_update(
        &mut self,
        caller: &Caller,
        command: &UpdateProfile,
    ) -> Result<Edited, Error> {
        self.edit::<UpdateProfile>(caller, command, asked!(command), |written, context| {
            commands::update_profile(written, command, context)
        })
    }

    /// `profile.remove`.
    pub fn profile_remove(
        &mut self,
        caller: &Caller,
        command: &RemoveProfile,
    ) -> Result<Edited, Error> {
        self.edit::<RemoveProfile>(caller, command, asked!(command), |written, context| {
            commands::remove_profile(written, command, context)
        })
    }

    /// `profile.attach-screen`.
    pub fn profile_attach_screen(
        &mut self,
        caller: &Caller,
        command: &AttachScreen,
    ) -> Result<Edited, Error> {
        self.edit::<AttachScreen>(caller, command, asked!(command), |written, _| {
            commands::attach_screen(written, command)
        })
    }

    /// `profile.detach-screen`.
    pub fn profile_detach_screen(
        &mut self,
        caller: &Caller,
        command: &DetachScreen,
    ) -> Result<Edited, Error> {
        self.edit::<DetachScreen>(caller, command, asked!(command), |written, _| {
            commands::detach_screen(written, command)
        })
    }

    /// `profile.set-home`.
    pub fn profile_set_home(
        &mut self,
        caller: &Caller,
        command: &SetHome,
    ) -> Result<Edited, Error> {
        self.edit::<SetHome>(caller, command, asked!(command), |written, _| {
            commands::set_home(written, command)
        })
    }

    /// `item.update`.
    pub fn item_update(&mut self, caller: &Caller, command: &UpdateItem) -> Result<Edited, Error> {
        self.edit::<UpdateItem>(caller, command, asked!(command), |written, context| {
            commands::update_item(written, command, context)
        })
    }

    /// `collection.create`.
    pub fn collection_create(
        &mut self,
        caller: &Caller,
        command: &CreateCollection,
    ) -> Result<Edited, Error> {
        self.edit::<CreateCollection>(caller, command, asked!(command), |written, context| {
            commands::create_collection(written, command, context)
        })
    }

    /// `collection.add`.
    pub fn collection_add(
        &mut self,
        caller: &Caller,
        command: &AddToCollection,
    ) -> Result<Edited, Error> {
        self.edit::<AddToCollection>(caller, command, asked!(command), |written, context| {
            commands::add_to_collection(written, command, context)
        })
    }

    /// `collection.remove-item`.
    pub fn collection_remove_item(
        &mut self,
        caller: &Caller,
        command: &RemoveFromCollection,
    ) -> Result<Edited, Error> {
        self.edit::<RemoveFromCollection>(caller, command, asked!(command), |written, _| {
            commands::remove_from_collection(written, command)
        })
    }

    /// `collection.move-item`.
    pub fn collection_move_item(
        &mut self,
        caller: &Caller,
        command: &MoveInCollection,
    ) -> Result<Edited, Error> {
        self.edit::<MoveInCollection>(caller, command, asked!(command), |written, _| {
            commands::move_in_collection(written, command)
        })
    }

    /// `collection.remove`.
    pub fn collection_remove(
        &mut self,
        caller: &Caller,
        command: &RemoveCollection,
    ) -> Result<Edited, Error> {
        self.edit::<RemoveCollection>(caller, command, asked!(command), |written, _| {
            commands::remove_collection(written, command)
        })
    }

    /// `rule.add`.
    pub fn rule_add(&mut self, caller: &Caller, command: &AddRule) -> Result<Edited, Error> {
        self.edit::<AddRule>(caller, command, asked!(command), |written, context| {
            commands::add_rule(written, command, context)
        })
    }

    /// `rule.update`.
    pub fn rule_update(&mut self, caller: &Caller, command: &UpdateRule) -> Result<Edited, Error> {
        self.edit::<UpdateRule>(caller, command, asked!(command), |written, context| {
            commands::update_rule(written, command, context)
        })
    }

    /// `rule.remove`.
    pub fn rule_remove(&mut self, caller: &Caller, command: &RemoveRule) -> Result<Edited, Error> {
        self.edit::<RemoveRule>(caller, command, asked!(command), |written, context| {
            commands::remove_rule(written, command, context)
        })
    }
}

impl Node {
    /// What `edits` would change, nothing written ([`Configuration::preview`]), judged for `caller` as the change
    /// would be: the step is traced as being made for the caller, as [`Node::config_traced`] traces a change, so that
    /// what is withheld from it is kept as the change keeps it. Nothing is applied, so nothing is written to the trail.
    fn previewed(&mut self, caller: &Caller, edits: &[Edit]) -> Result<Previewed, Error> {
        let change = Change {
            edits: edits.to_vec(),
            session: None,
            description: None,
        };
        let before = self.tracing.replace(audit::Tracing {
            caller: caller.clone(),
            what: audit::changed(&change),
            written: None,
            refused: None,
        });
        let previewed =
            self.with_configuration(|configuration, node| configuration.preview(node, edits));
        self.tracing = before;
        previewed
    }

    /// Whether the node has the behaviour `behaviour`, as the configuration's check knows its behaviours.
    fn knows_behaviour(&self, behaviour: &str) -> bool {
        (behaviour
            .parse::<jukelet_core::behaviour::BehaviourKey>()
            .ok())
        .is_some_and(|key| {
            self.config
                .behaviours
                .definitions()
                .get(key.as_str())
                .is_some()
        })
    }
}

/// The commands of this module, by their names.
const COMMANDS: [&str; 28] = [
    CreateScreen::NAME,
    UpdateScreen::NAME,
    RemoveScreen::NAME,
    AddTile::NAME,
    UpdateTile::NAME,
    MoveTile::NAME,
    RemoveTile::NAME,
    BindTile::NAME,
    UnbindTile::NAME,
    HideTile::NAME,
    ShowTile::NAME,
    SetBehaviour::NAME,
    ClearBehaviour::NAME,
    CreateProfile::NAME,
    UpdateProfile::NAME,
    RemoveProfile::NAME,
    AttachScreen::NAME,
    DetachScreen::NAME,
    SetHome::NAME,
    UpdateItem::NAME,
    CreateCollection::NAME,
    AddToCollection::NAME,
    RemoveFromCollection::NAME,
    MoveInCollection::NAME,
    RemoveCollection::NAME,
    AddRule::NAME,
    UpdateRule::NAME,
    RemoveRule::NAME,
];

/// What an edit at `path` changes in `merged`, and the whole tile where it changes something of one.
fn reached<'a>(path: &[String], merged: &'a Written) -> Option<&'a Value> {
    let reach = match path {
        [screens, _, placements, _, ..] if screens == "screens" && placements == "placements" => 4,
        _ => path.len(),
    };
    let (first, rest) = path.split_first()?;
    (rest.iter().take(reach.saturating_sub(1)))
        .try_fold(merged.get(first)?, |value, key| value.get(key))
}

/// What a command would do, for a call that waits for a person (D584): its edits, and what each changes as the
/// configuration writes it now, the whole tile where it changes something of one. A call approved later is made only
/// while this is the same, so that a removal takes away the tile the person saw, and a new tile goes where it would
/// have gone.
fn fingerprint(edits: &[Edit], merged: &Written) -> String {
    let reached: Vec<Option<&Value>> = (edits.iter())
        .map(|edit| match edit {
            Edit::Set { path, .. } | Edit::Drop { path } => reached(path, merged),
        })
        .collect();
    format!("{edits:?} {reached:?}")
}

/// A command of this module by its name, with `arguments` as its body, made into edits against `written`; none for
/// another operation, and none where the body is not the command's.
fn compile_named(
    name: &str,
    arguments: &Value,
    written: &Written,
    context: &Context,
) -> Option<Result<Compiled, Error>> {
    fn read<T: serde::de::DeserializeOwned>(arguments: &Value) -> Option<T> {
        T::deserialize(arguments).ok()
    }
    Some(match name {
        CreateScreen::NAME => commands::create_screen(written, &read(arguments)?, context),
        UpdateScreen::NAME => commands::update_screen(written, &read(arguments)?, context),
        RemoveScreen::NAME => commands::remove_screen(written, &read(arguments)?, context),
        AddTile::NAME => commands::add_tile(written, &read(arguments)?, context),
        UpdateTile::NAME => commands::update_tile(written, &read(arguments)?, context),
        MoveTile::NAME => commands::move_tile(written, &read(arguments)?, context),
        RemoveTile::NAME => commands::remove_tile(written, &read(arguments)?),
        BindTile::NAME => commands::bind_tile(written, &read(arguments)?),
        UnbindTile::NAME => commands::unbind_tile(written, &read(arguments)?),
        HideTile::NAME => commands::hide_tile(written, &read(arguments)?),
        ShowTile::NAME => commands::show_tile(written, &read(arguments)?),
        SetBehaviour::NAME => {
            let set: SetBehaviour = read(arguments)?;
            commands::set_behaviour(written, &set.behaviour, &set.place(), &set.value, context)
        }
        ClearBehaviour::NAME => {
            let clear: ClearBehaviour = read(arguments)?;
            commands::clear_behaviour(written, &clear.behaviour, &clear.place())
        }
        CreateProfile::NAME => commands::create_profile(written, &read(arguments)?, context),
        UpdateProfile::NAME => commands::update_profile(written, &read(arguments)?, context),
        RemoveProfile::NAME => commands::remove_profile(written, &read(arguments)?, context),
        AttachScreen::NAME => commands::attach_screen(written, &read(arguments)?),
        DetachScreen::NAME => commands::detach_screen(written, &read(arguments)?),
        SetHome::NAME => commands::set_home(written, &read(arguments)?),
        UpdateItem::NAME => commands::update_item(written, &read(arguments)?, context),
        CreateCollection::NAME => commands::create_collection(written, &read(arguments)?, context),
        AddToCollection::NAME => commands::add_to_collection(written, &read(arguments)?, context),
        RemoveFromCollection::NAME => commands::remove_from_collection(written, &read(arguments)?),
        MoveInCollection::NAME => commands::move_in_collection(written, &read(arguments)?),
        RemoveCollection::NAME => commands::remove_collection(written, &read(arguments)?),
        AddRule::NAME => commands::add_rule(written, &read(arguments)?, context),
        UpdateRule::NAME => commands::update_rule(written, &read(arguments)?, context),
        RemoveRule::NAME => commands::remove_rule(written, &read(arguments)?, context),
        _ => return None,
    })
}

/// The actions that a key a token binds waits for a person to confirm (ADR 0023, F-MCP-7): switching the profile,
/// which can lift what a profile restricts, starting or stopping a mode, which lifts or sets a standing restriction,
/// and sending an HTTP request, which reaches past the node.
const GUARDED_ACTIONS: [&str; 4] = ["profile.switch", "mode.start", "mode.stop", "http.request"];

/// The first of [`GUARDED_ACTIONS`] that the edits make a key do, which it does not do now: for each tile the edits
/// reach, what it does as `merged` writes it is set beside what it would do with the edits made, its own action and
/// every step of its gestures, each with its `with`; a step of a guarded action that is new or changed counts, however
/// the edits write it, as a whole tile, a map of fields or one field (`action` alone, or a `with` of an action the tile
/// does already). Edits outside the screens' tiles are walked for such a step written whole.
fn guarded_action(edits: &[Edit], merged: &Written) -> Option<&'static str> {
    let mut tiles: Vec<&[String]> = Vec::new();
    for edit in edits {
        let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
        match path.as_slice() {
            [screens, _, placements, _, ..]
                if screens == "screens" && placements == "placements" =>
            {
                if !tiles.contains(&&path[..4]) {
                    tiles.push(&path[..4]);
                }
            }
            _ => {
                if let Edit::Set { value, .. } = edit {
                    let mut steps = Vec::new();
                    steps_of(value, "", &mut steps);
                    if let Some(action) = (steps.iter())
                        .find_map(|(_, action, with)| does_guarded(action, with.as_ref(), merged))
                    {
                        return Some(action);
                    }
                }
            }
        }
    }
    for tile in tiles {
        let now = reached(tile, merged).cloned();
        let mut then = now.clone().unwrap_or(Value::Null);
        for edit in edits {
            let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
            let Some(rest) = path.strip_prefix(tile) else {
                continue;
            };
            match edit {
                Edit::Set { value, .. } => put(&mut then, rest, value),
                Edit::Drop { .. } => take(&mut then, rest),
            }
        }
        let (mut before, mut after) = (Vec::new(), Vec::new());
        if let Some(now) = &now {
            steps_of(now, "", &mut before);
        }
        steps_of(&then, "", &mut after);
        let new = (after.iter()).filter(|step| !before.contains(step));
        if let Some(action) = new
            .into_iter()
            .find_map(|(_, action, with)| does_guarded(action, with.as_ref(), merged))
        {
            return Some(action);
        }
        // What each gesture does as it runs, not as it is written: a binding taken away, or `tile.default`, leaves a
        // gesture to the tile's own action, which a written step did not show.
        let now = now.unwrap_or(Value::Null);
        for gesture in GESTURES {
            let before = gesture_reaches(&now, gesture, merged);
            let after = gesture_reaches(&then, gesture, merged);
            if let Some((action, _)) = after.difference(&before).next() {
                return guarded(action);
            }
        }
    }
    None
}

/// The gestures of a tile whose steps a press of it runs.
const GESTURES: [&str; 5] = ["press", "long-press", "double-press", "turn", "turn-press"];

/// The steps of [`GUARDED_ACTIONS`] that `gesture` of `tile` runs, each with its `with` as written, at any depth of
/// the scenes it runs: its binding's steps, `tile.default` among them read as the tile's own action; without a
/// binding, a press does the tile's own action, and a long or a double press what a press does, as they do on a key
/// that binds none (`core.gesture.long-press` is `press` unless a behaviour says otherwise); a turn without a binding
/// does nothing.
fn gesture_reaches(tile: &Value, gesture: &str, merged: &Written) -> BTreeSet<(String, String)> {
    let own = || -> Vec<(String, Option<Value>)> {
        (tile.get("action").and_then(Value::as_str))
            .map(|action| (action.to_owned(), tile.get("with").cloned()))
            .into_iter()
            .collect()
    };
    let bound = |gesture: &str| -> Option<Vec<(String, Option<Value>)>> {
        let binding = tile.get("gestures")?.get(gesture)?;
        let steps = match binding {
            Value::Array(steps) => steps.iter().collect(),
            step => vec![step],
        };
        let mut done = Vec::new();
        for step in steps {
            let Some(action) =
                (step.get("do").or_else(|| step.get("action"))).and_then(Value::as_str)
            else {
                continue;
            };
            match action {
                "tile.default" => done.extend(own()),
                _ => done.push((action.to_owned(), step.get("with").cloned())),
            }
        }
        Some(done)
    };
    let steps = match gesture {
        "press" => bound("press").unwrap_or_else(own),
        "long-press" | "double-press" => bound(gesture)
            .or_else(|| bound("press"))
            .unwrap_or_else(own),
        _ => bound(gesture).unwrap_or_default(),
    };
    let mut reached = BTreeSet::new();
    let mut followed = BTreeSet::new();
    for (action, with) in steps {
        guarded_steps(&action, with.as_ref(), merged, &mut followed, &mut reached);
    }
    reached
}

/// Adds to `reached` the step `action` with `with` where it is one of [`GUARDED_ACTIONS`], and, for `scene.run`, those
/// of the scene's steps and of the scenes they run, each scene once.
fn guarded_steps(
    action: &str,
    with: Option<&Value>,
    merged: &Written,
    followed: &mut BTreeSet<String>,
    reached: &mut BTreeSet<(String, String)>,
) {
    if guarded(action).is_some() {
        reached.insert((
            action.to_owned(),
            with.map(Value::to_string).unwrap_or_default(),
        ));
        return;
    }
    let Some(key) = (with
        .and_then(|with| with.get("scene"))
        .and_then(Value::as_str))
    .filter(|_| action == "scene.run") else {
        return;
    };
    if !followed.insert(key.to_owned()) {
        return;
    }
    let steps = (merged.get("scenes"))
        .and_then(|scenes| scenes.get(key))
        .and_then(|scene| scene.get("steps"));
    let mut done = Vec::new();
    if let Some(steps) = steps {
        steps_of(steps, "", &mut done);
    }
    for (_, action, with) in done {
        guarded_steps(&action, with.as_ref(), merged, followed, reached);
    }
}

/// `refused`, a refusal of `edit`, which detaches `key` from a list of a mode or a profile ([`Compiled::detached`]),
/// with the list named before why: `'kids' is in the screens of the mode 'night', and an edit of 'modes' needs …`. For
/// a profile the caller may not be told of the message is made whole here, with the refusal's kind and reason and
/// nothing of its text or of the edit's path: that the screen is in the screens of a profile the caller may not edit,
/// or whose edit a person confirms first. That some such profile holds the screen is all it tells (D596).
fn in_the_list(key: &str, edit: &Edit, hidden: &BTreeSet<String>, refused: Error) -> Error {
    let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
    let list = path.get(2).map_or("list", String::as_str);
    let holder = match (path.first().map(String::as_str), path.get(1)) {
        (Some("modes"), Some(mode)) => format!("the mode '{mode}'"),
        (Some("profiles"), Some(profile)) if hidden.contains(profile) => {
            let why = match refused.reason.as_deref() {
                Some(crate::permissions::CONFIRMATION_NEEDED) => {
                    "whose edit is made with a token only once a signed-in person confirms it"
                }
                _ => "that this caller may not edit",
            };
            return Error {
                message: format!("'{key}' is in the {list} of a profile {why}"),
                ..refused
            };
        }
        (Some("profiles"), Some(profile)) => format!("the profile '{profile}'"),
        _ => return refused,
    };
    Error {
        message: format!(
            "'{key}' is in the {list} of {holder}, and {}",
            refused.message
        ),
        ..refused
    }
}

/// The guarded action a step does, `action` with `with`: its own, or, for `scene.run`, the first a step of the scene
/// does, at any depth of the scenes it runs, as a press runs them ([`Config::requests_on_keys`] reads a scene's
/// steps so). A scene is followed once, so that scenes that run each other end.
///
/// [`Config::requests_on_keys`]: jukelet_core::config::Config::requests_on_keys
fn does_guarded(action: &str, with: Option<&Value>, merged: &Written) -> Option<&'static str> {
    fn scene(key: &str, merged: &Written, followed: &mut BTreeSet<String>) -> Option<&'static str> {
        if !followed.insert(key.to_owned()) {
            return None;
        }
        let steps = (merged.get("scenes"))
            .and_then(|scenes| scenes.get(key))
            .and_then(|scene| scene.get("steps"))?;
        let mut done = Vec::new();
        steps_of(steps, "", &mut done);
        done.iter().find_map(|(_, action, with)| {
            guarded(action).or_else(|| {
                let next = (with.as_ref())
                    .and_then(|with| with.get("scene"))
                    .and_then(Value::as_str)
                    .filter(|_| action == "scene.run")?;
                scene(next, merged, followed)
            })
        })
    }
    if let Some(found) = guarded(action) {
        return Some(found);
    }
    let run = with
        .and_then(|with| with.get("scene"))
        .and_then(Value::as_str);
    match (action, run) {
        ("scene.run", Some(key)) => scene(key, merged, &mut BTreeSet::new()),
        _ => None,
    }
}

/// The guarded action `action` is, if it is one.
fn guarded(action: &str) -> Option<&'static str> {
    GUARDED_ACTIONS
        .into_iter()
        .find(|guarded| *guarded == action)
}

/// The actions a value of the configuration does, at any depth: a map's `action` or `do`, each with the map's `with`
/// and where it is.
fn steps_of(value: &Value, at: &str, steps: &mut Vec<(String, String, Option<Value>)>) {
    match value {
        Value::Object(map) => {
            for word in ["action", "do"] {
                if let Some(action) = map.get(word).and_then(Value::as_str) {
                    steps.push((at.to_owned(), action.to_owned(), map.get("with").cloned()));
                }
            }
            for (key, value) in map {
                steps_of(value, &format!("{at}/{key}"), steps);
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                steps_of(value, &format!("{at}/{index}"), steps);
            }
        }
        _ => {}
    }
}

/// `value` put at `path` within `into`, as the household's documents take an edit: a map over a map key by key, a key
/// whose value is the removal marker taken away.
fn put(into: &mut Value, path: &[String], value: &Value) {
    let Some((first, rest)) = path.split_first() else {
        match (into.as_object_mut(), value.as_object()) {
            (Some(into), Some(value)) if !is_marker(value) => {
                for (key, value) in value {
                    match value.as_object().is_some_and(is_marker) {
                        true => {
                            into.remove(key);
                        }
                        false => put(into.entry(key.clone()).or_insert(Value::Null), &[], value),
                    }
                }
            }
            _ => *into = value.clone(),
        }
        return;
    };
    if !into.is_object() {
        *into = Value::Object(serde_json::Map::new());
    }
    if let Some(map) = into.as_object_mut() {
        if rest.is_empty() && value.as_object().is_some_and(is_marker) {
            map.remove(first);
            return;
        }
        put(map.entry(first.clone()).or_insert(Value::Null), rest, value);
    }
}

/// `into` without what is at `path`.
fn take(into: &mut Value, path: &[String]) {
    match path {
        [] => *into = Value::Null,
        [last] => {
            if let Some(map) = into.as_object_mut() {
                map.remove(last);
            }
        }
        [first, rest @ ..] => {
            if let Some(inner) = into.get_mut(first) {
                take(inner, rest);
            }
        }
    }
}

/// Whether a map is the removal marker, `{ "$remove": true }`.
fn is_marker(map: &serde_json::Map<String, Value>) -> bool {
    map.len() == 1 && map.get(jukelet_core::config::layers::REMOVE) == Some(&Value::Bool(true))
}

/// Whether an edit names a profile `hidden` says the caller may not be told of, by its path or its value.
fn names_hidden(edit: &Edit, hidden: &BTreeSet<String>) -> bool {
    let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
    let mut named = BTreeSet::new();
    if let Some(at) = path.iter().position(|key| key == "profiles")
        && let Some(profile) = path.get(at + 1)
    {
        named.insert(profile.clone());
    }
    if let Edit::Set { value, .. } = edit {
        profiles_named(value, &mut named);
    }
    named.iter().any(|profile| hidden.contains(profile))
}

/// The profiles a change names, read only where the configuration takes a profile's key ([`profiles_named`]) and
/// never from the words of a text the household chose, as a label (D610): the profiles the edits' values name, the
/// keys after `profiles` in the edits' paths, and those that what each edit replaces or takes away names in `merged`,
/// the configuration as written before it, as a whole tile that `tile.remove` takes away. A label that is a profile's
/// key names nobody, so the answer to it is the answer to any other label.
fn named_by(edits: &[Edit], merged: &Written) -> BTreeSet<String> {
    let at = |path: &[String]| -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        (rest.iter()).try_fold(merged.get(first)?, |value, key| value.get(key))
    };
    let mut named = BTreeSet::new();
    for edit in edits {
        let path = match edit {
            Edit::Set { path, value } => {
                profiles_named(value, &mut named);
                path
            }
            Edit::Drop { path } => path,
        };
        if let Some(at) = path.iter().position(|key| key == "profiles")
            && let Some(profile) = path.get(at + 1)
        {
            named.insert(profile.clone());
        }
        // Read as the member it is, so that a value at `…, profile` names that profile.
        if let (Some(member), Some(before)) = (path.last(), at(path)) {
            let replaced = serde_json::Map::from_iter([(member.clone(), before.clone())]);
            profiles_named(&Value::Object(replaced), &mut named);
        }
    }
    named
}

/// Whether an edit of `edits` reaches a map keyed by profiles ([`keyed_by_profiles`]) that holds an entry of a profile
/// in `hidden`, in `merged`, the configuration as written before the change, or as the edits leave it: an edit at,
/// above or within such a map, whose lines may show the entry's key wherever it is written. A line that holds such an
/// entry beside what an edit elsewhere rewrites, in flow style, is known by where the entry is written
/// ([`Previewed::shows_withheld`]). Both are judged by paths and by the documents as their reader finds them, never by
/// the words of the patch, so that a label that is a hidden profile's key is answered as any other label.
///
/// [`Previewed::shows_withheld`]: crate::node::Previewed::shows_withheld
///
/// [`keyed_by_profiles`]: crate::config::withheld::keyed_by_profiles
fn reaches_hidden_entries(edits: &[Edit], merged: &Written, hidden: &BTreeSet<String>) -> bool {
    fn maps(
        value: &Value,
        path: &mut Vec<String>,
        hidden: &BTreeSet<String>,
        found: &mut Vec<Vec<String>>,
    ) {
        let Value::Object(map) = value else {
            return;
        };
        if crate::config::withheld::keyed_by_profiles(path)
            && map.keys().any(|key| hidden.contains(key))
        {
            found.push(path.clone());
        }
        for (key, value) in map {
            path.push(key.clone());
            maps(value, path, hidden, found);
            path.pop();
        }
    }
    if hidden.is_empty() {
        return false;
    }
    let before = Value::Object(merged.clone());
    let mut after = before.clone();
    for edit in edits {
        match edit {
            Edit::Set { path, value } => put(&mut after, path, value),
            Edit::Drop { path } => take(&mut after, path),
        }
    }
    let mut found = Vec::new();
    for document in [&before, &after] {
        maps(document, &mut Vec::new(), hidden, &mut found);
    }
    let reaches = |path: &[String], map: &[String]| path.starts_with(map) || map.starts_with(path);
    (edits.iter()).any(|edit| {
        let (Edit::Set { path, .. } | Edit::Drop { path }) = edit;
        found.iter().any(|map| reaches(path, map))
    })
}

/// A patch as a caller is given it: withheld where the change names a profile `hidden` says the caller may not be
/// told of ([`named_by`]), with the profiles of the household it names otherwise.
fn shown_patch(
    patch: String,
    named: BTreeSet<String>,
    profiles: &BTreeSet<String>,
    hidden: &BTreeSet<String>,
) -> (String, bool, Vec<String>) {
    if named.iter().any(|profile| hidden.contains(profile)) {
        return (String::new(), true, Vec::new());
    }
    let named = named
        .into_iter()
        .filter(|profile| profiles.contains(profile));
    (patch, false, named.collect())
}

/// `patch` with the name of each document it changes that names a profile in `hidden` written
/// [`WITHHELD_DOCUMENT`](crate::config::withheld::WITHHELD_DOCUMENT) in its headers (`--- a/…`, `+++ b/…`), as
/// `config.get`'s origins write it ([`names_untold`](crate::config::withheld::names_untold)): a change in `dad.yaml`
/// tells of Dad by the file's name alone.
fn documents_withheld(
    patch: String,
    hidden: &BTreeSet<String>,
    folder: Option<&std::path::Path>,
) -> String {
    if hidden.is_empty() {
        return patch;
    }
    let lines: Vec<&str> = patch.split_inclusive('\n').collect();
    // A file's headers are a `--- ` line and the `+++ ` line right after it; a line the patch takes away that starts
    // with two dashes is no header.
    let header = |at: usize| {
        let pair = |first: usize| {
            (lines.get(first)).is_some_and(|line| line.starts_with("--- "))
                && (lines.get(first + 1)).is_some_and(|line| line.starts_with("+++ "))
        };
        pair(at) || (at > 0 && pair(at - 1))
    };
    let mut shown = String::with_capacity(patch.len());
    for (at, line) in lines.iter().enumerate() {
        let written = line.trim_end_matches(['\n', '\r']);
        let prefix = ["--- a/", "+++ b/", "--- ", "+++ "]
            .into_iter()
            .find(|prefix| written.starts_with(prefix))
            .filter(|_| header(at));
        match prefix {
            Some(prefix)
                if crate::config::withheld::names_untold(
                    &written[prefix.len()..],
                    hidden,
                    folder,
                ) =>
            {
                shown.push_str(prefix);
                shown.push_str(crate::config::withheld::WITHHELD_DOCUMENT);
                shown.push_str(&line[written.len()..]);
            }
            _ => shown.push_str(line),
        }
    }
    shown
}

/// Whether a line the patch adds or takes away holds what `config.get` leaves out of an address
/// ([`jukelet_plugin_api::log::text`]): the name and password before its host, its query, a segment that looks like a
/// token.
fn grants_access_in(patch: &str) -> bool {
    (patch.lines())
        .filter(|line| !line.starts_with("+++") && !line.starts_with("---"))
        .filter_map(|line| line.strip_prefix('+').or_else(|| line.strip_prefix('-')))
        .any(|line| jukelet_plugin_api::log::text(line) != line)
}

/// Whether a refusal is one a person's confirmation lifts.
fn waits(refused: &Error) -> bool {
    refused.kind == ErrorKind::Permission
        && refused.reason.as_deref() == Some(crate::permissions::CONFIRMATION_NEEDED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn path(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    /// An edit reaches a hidden profile's behaviours where it writes at, above or within the map that holds them; what
    /// is beside the map is judged by where it is written ([`crate::node::Previewed::shows_withheld`]).
    #[test]
    fn what_reaches_a_hidden_profile_s_entry_is_judged_by_its_path() {
        let Value::Object(merged) = json!({ "screens": { "stories": {
            "name": "Stories",
            "behaviours": { "profiles": { "dad": { "core.next": "group" }, "family": { "core.next": "artist" } } },
            "placements": { "album": { "label": "Albums" } },
        } } }) else {
            unreachable!()
        };
        let hidden: BTreeSet<String> = ["dad".to_owned()].into();
        let set = |keys: &[&str], value: Value| Edit::Set {
            path: path(keys),
            value,
        };
        // The behaviours set whole, written back as shown with the family's changed.
        let as_shown = json!({ "profiles": { "private": { "core.next": "group" }, "family": { "core.next": "group" } } });
        for edit in [
            set(&["screens", "stories", "behaviours"], as_shown),
            set(
                &[
                    "screens",
                    "stories",
                    "behaviours",
                    "profiles",
                    "family",
                    "core.next",
                ],
                json!("group"),
            ),
            Edit::Drop {
                path: path(&["screens", "stories"]),
            },
        ] {
            assert!(
                reaches_hidden_entries(core::slice::from_ref(&edit), &merged, &hidden),
                "{edit:?}"
            );
        }
        for edit in [
            set(
                &["screens", "stories", "behaviours", "core.next"],
                json!("group"),
            ),
            set(&["screens", "stories", "name"], json!("Bajki")),
            set(
                &["screens", "stories", "placements", "album", "label"],
                json!("Dad"),
            ),
            set(&["screens", "music"], json!({ "name": "Music" })),
        ] {
            assert!(
                !reaches_hidden_entries(core::slice::from_ref(&edit), &merged, &hidden),
                "{edit:?}"
            );
        }
        let edit = set(&["screens", "stories", "name"], json!("Bajki"));
        assert!(!reaches_hidden_entries(
            core::slice::from_ref(&edit),
            &merged,
            &BTreeSet::new()
        ));
    }
}
