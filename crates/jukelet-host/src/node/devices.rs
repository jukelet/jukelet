//! `node.devices`: the devices of outputs and surfaces that the node sees, whether the configuration uses them yet or
//! not, with what a change of the configuration writes to use one (F-WEB-3).

use super::{Finding, FoundDevice, Node, output_key};
use crate::caller::Caller;
use jukelet_api::error::Error;
use jukelet_api::node::{
    DeviceInstance, DeviceKind, DevicePlugin, DeviceState, Devices, FoundBy, NewInstance,
    SeenDevice, SeenDevices,
};
use jukelet_domain::id::{ConfigKey, Slug};
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Duration;

/// How long what a search found is answered before a call searches again.
const SEARCH_AGAIN: Duration = Duration::from_secs(60);

/// How long a search may run before the answer stops saying `searching` and says that it has not ended. No other
/// search of the plugin begins until it ends, and what it finds then is taken.
const SEARCH_AT_MOST: Duration = Duration::from_secs(30);

/// What a search answers.
type Answer = Result<Vec<FoundDevice>, String>;

/// What searched for the devices of a plugin the configuration has no instance of.
#[derive(Default)]
pub(super) struct Searched {
    /// What the last search that found something found, which a later search that fails leaves listed.
    found: Vec<FoundDevice>,
    /// Why the last search that ended failed, if it did.
    failed: Option<String>,
    /// When the last search began, by the node's running time.
    began: Option<Duration>,
    /// The answer of the search under way, which its thread sends as it ends.
    running: Option<mpsc::Receiver<Answer>>,
}

impl Searched {
    /// Takes what the search under way found, once it ended, however late.
    fn take(&mut self) {
        let Some(answer) = &self.running else {
            return;
        };
        match answer.try_recv() {
            Ok(Ok(found)) => {
                self.found = found;
                self.failed = None;
            }
            Ok(Err(reason)) => self.failed = Some(reason),
            Err(mpsc::TryRecvError::Empty) => return,
            // The thread ended without an answer: the search panicked.
            Err(mpsc::TryRecvError::Disconnected) => self.failed = Some("the search failed".into()),
        }
        self.running = None;
    }

    /// Begins a search unless one has not ended or the last began within [`SEARCH_AGAIN`].
    fn begin(&mut self, search: &super::DeviceSearch, now: Duration) {
        let recent = (self.began).is_some_and(|began| now.saturating_sub(began) < SEARCH_AGAIN);
        if self.running.is_some() || recent {
            return;
        }
        let (send, answer) = mpsc::channel();
        let search = search.clone();
        let begun = std::thread::Builder::new()
            .name("device search".into())
            .spawn(move || drop(send.send(search())));
        self.began = Some(now);
        match begun {
            Ok(_) => self.running = Some(answer),
            Err(error) => self.failed = Some(format!("the search cannot begin: {error}")),
        }
    }

    /// Whether a search runs that has not run longer than [`SEARCH_AT_MOST`].
    fn searching(&self, now: Duration) -> bool {
        self.running.is_some() && !self.overdue(now)
    }

    /// Whether the search under way has run longer than [`SEARCH_AT_MOST`].
    fn overdue(&self, now: Duration) -> bool {
        self.running.is_some()
            && (self.began).is_some_and(|began| now.saturating_sub(began) >= SEARCH_AT_MOST)
    }

    /// Why the search did not find what it was to, if it did not.
    fn reason(&self, now: Duration) -> Option<String> {
        if self.overdue(now) {
            return Some(format!(
                "the search did not end within {} s",
                SEARCH_AT_MOST.as_secs()
            ));
        }
        self.failed.clone()
    }

    /// What the last search that did not fail found.
    fn found(&self) -> &[FoundDevice] {
        &self.found
    }
}

impl Node {
    /// `node.devices`: the devices of outputs and surfaces that the node sees, by plugin, with what `config.change`
    /// writes to use one. A plugin the configuration has no instance of is searched, at most once a minute.
    pub fn devices(&mut self, caller: &Caller) -> Result<SeenDevices, Error> {
        crate::permissions::check::<Devices>(caller, None)?;
        let now = self.running;
        let mut plugins: BTreeMap<(DeviceKind, Slug), DevicePlugin> = BTreeMap::new();
        let entry = |plugins: &mut BTreeMap<(DeviceKind, Slug), DevicePlugin>,
                     kind: DeviceKind,
                     plugin: &Slug| {
            (plugins.entry((kind, plugin.clone())))
                .or_insert_with(|| DevicePlugin {
                    kind,
                    plugin: plugin.to_string(),
                    found_by: FoundBy::Instances,
                    reason: None,
                    searching: false,
                    add: None,
                    devices: Vec::new(),
                })
                .devices
                .len()
        };
        // The outputs of the configuration, with the devices their instances report, and those a station plays on
        // that they do not report.
        for (key, instance) in &self.config.outputs {
            entry(&mut plugins, DeviceKind::Output, &instance.plugin);
            let running = (self.outputs.values()).find(|running| running.key == *key);
            let reported = running
                .filter(|running| !running.plugin.failed())
                .map(|running| &running.names);
            let mut devices: BTreeMap<String, SeenDevice> = BTreeMap::new();
            for (id, name) in reported.into_iter().flatten() {
                let Some(output) = output_key(key, id) else {
                    continue;
                };
                devices.insert(
                    id.clone(),
                    SeenDevice {
                        id: id.clone(),
                        name: name.clone(),
                        model: self.model_of(DeviceKind::Output, &instance.plugin, id),
                        state: DeviceState::Available,
                        instance: Some(DeviceInstance {
                            name: key.to_string(),
                            station: None,
                        }),
                        stations: Vec::new(),
                        output: Some(output),
                    },
                );
            }
            for station in (self.config.stations.iter()).filter(|station| station.output == *key) {
                let device =
                    (devices.entry(station.device.clone())).or_insert_with(|| SeenDevice {
                        id: station.device.clone(),
                        name: station.device.clone(),
                        model: self.model_of(DeviceKind::Output, &instance.plugin, &station.device),
                        state: DeviceState::Unreachable,
                        instance: Some(DeviceInstance {
                            name: key.to_string(),
                            station: None,
                        }),
                        stations: Vec::new(),
                        output: output_key(key, &station.device),
                    });
                device.stations.push(station.key.clone());
            }
            let listed = (plugins.get_mut(&(DeviceKind::Output, instance.plugin.clone())))
                .expect("the plugin was entered above");
            listed
                .devices
                .extend(devices.into_values().map(|mut device| {
                    device.stations.sort();
                    device
                }));
        }
        // The surfaces of the stations, with the devices their instances report: each used by its station.
        for station in &self.config.stations {
            for (index, instance) in station.surfaces.iter().enumerate() {
                entry(&mut plugins, DeviceKind::Surface, &instance.plugin);
                let place = super::place(&station.surfaces, index);
                let running = (self.surfaces.values())
                    .find(|running| running.station == station.key && running.place == place)
                    .filter(|running| !running.plugin.failed());
                let devices: Vec<SeenDevice> = (running.into_iter())
                    .flat_map(|running| running.names.iter())
                    .map(|(id, name)| SeenDevice {
                        id: id.clone(),
                        name: name.clone(),
                        model: self.model_of(DeviceKind::Surface, &instance.plugin, id),
                        state: DeviceState::Available,
                        instance: Some(DeviceInstance {
                            name: place.clone(),
                            station: Some(station.key.clone()),
                        }),
                        stations: vec![station.key.clone()],
                        output: None,
                    })
                    .collect();
                let listed = (plugins.get_mut(&(DeviceKind::Surface, instance.plugin.clone())))
                    .expect("the plugin was entered above");
                listed.devices.extend(devices);
            }
        }
        // The program's plugins the configuration has no instance of: searched, or said not to be searchable.
        let findable = self.findable.clone();
        for findable in &findable {
            let key = (findable.kind, findable.plugin.clone());
            if plugins.contains_key(&key) {
                continue;
            }
            let add = NewInstance {
                key: match findable.kind {
                    DeviceKind::Output => Some(self.free_output_key(&findable.plugin)),
                    DeviceKind::Surface => None,
                },
                instance: serde_json::json!({ "plugin": findable.plugin.to_string() }),
            };
            let mut listed = DevicePlugin {
                kind: findable.kind,
                plugin: findable.plugin.to_string(),
                found_by: FoundBy::NotSearchable,
                reason: None,
                searching: false,
                add: Some(add.clone()),
                devices: Vec::new(),
            };
            match &findable.finding {
                // Such a plugin's instance needs settings the node does not know, as a source or the keys of a deck,
                // so an instance without them would be refused: none is proposed.
                Finding::Not(reason) => {
                    listed.reason = Some(reason.clone());
                    listed.add = None;
                }
                Finding::Search(search) => {
                    let searched = self.searches.entry(key.clone()).or_default();
                    searched.take();
                    searched.begin(search, now);
                    searched.take();
                    listed.found_by = FoundBy::Search;
                    listed.searching = searched.searching(now);
                    listed.reason = searched.reason(now);
                    let mut found: Vec<&FoundDevice> = searched.found().iter().collect();
                    found.sort_by(|one, other| one.id.cmp(&other.id));
                    found.dedup_by(|one, other| one.id == other.id);
                    for device in found {
                        // A device an instance could not name is not used by it, so it is not offered.
                        let output = match (&add.key, findable.kind) {
                            (Some(key), DeviceKind::Output) => match output_key(key, &device.id) {
                                Some(output) => Some(output),
                                None => continue,
                            },
                            _ if device.id.parse::<ConfigKey>().is_err() => continue,
                            _ => None,
                        };
                        listed.devices.push(SeenDevice {
                            id: device.id.clone(),
                            name: device.name.clone(),
                            model: device.model.clone(),
                            state: DeviceState::Available,
                            instance: None,
                            stations: Vec::new(),
                            output,
                        });
                    }
                }
            }
            plugins.insert(key, listed);
        }
        Ok(SeenDevices {
            plugins: plugins.into_values().collect(),
        })
    }

    /// What the last search said the device is, where one found it before the configuration had an instance of its
    /// plugin.
    fn model_of(&self, kind: DeviceKind, plugin: &Slug, id: &str) -> Option<String> {
        let searched = self.searches.get(&(kind, plugin.clone()))?;
        (searched.found().iter())
            .find(|found| found.id == id)
            .and_then(|found| found.model.clone())
    }

    /// A key of `outputs` that no output has: the plugin's name, or that name with the first number from 2 that makes
    /// it free.
    fn free_output_key(&self, plugin: &Slug) -> ConfigKey {
        let free = |key: &ConfigKey| !self.config.outputs.contains_key(key);
        let named: ConfigKey = (plugin.to_string().parse()).expect("a plugin's name is a key");
        if free(&named) {
            return named;
        }
        (2..)
            .filter_map(|number| format!("{plugin}-{number}").parse::<ConfigKey>().ok())
            .find(free)
            .expect("some number makes a free key")
    }
}
