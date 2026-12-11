//! A simulated integration (contract 0.17): a bridge to a home automation system that is not there.

use jukelet_plugin_api::api::Kind;
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::integration::Integration;
use std::collections::{BTreeMap, VecDeque};

/// An integration whose service is a test. It keeps every event it was handed and every answer to what it asked;
/// what its service asks for, a test hands it with [`send`](Self::send), and it asks the node at its next turn
/// ([`Integration::poll`]), as an integration passes on what its service sent.
pub struct SimulatedIntegration {
    host: Box<dyn HostApi>,
    /// The events handed to it, as JSON, in order.
    changes: Vec<String>,
    /// What its service asked for and it has not asked the node yet.
    to_send: VecDeque<(Kind, String, String)>,
    /// The requests asked and not yet answered, by their number, with the operation's name.
    waiting: BTreeMap<u64, String>,
    /// The answers, in the order they came, each with the request's number and the operation's name.
    answers: Vec<(u64, String, Result<String, String>)>,
}

impl SimulatedIntegration {
    pub fn new(host: Box<dyn HostApi>) -> Self {
        Self {
            host,
            changes: Vec::new(),
            to_send: VecDeque::new(),
            waiting: BTreeMap::new(),
            answers: Vec::new(),
        }
    }

    /// Its service asks for the operation of the API with this name and kind, with this input as JSON; the
    /// integration asks the node at its next turn.
    pub fn send(&mut self, kind: Kind, name: &str, input: &str) {
        self.to_send.push_back((kind, name.into(), input.into()));
    }

    /// The events handed to it since the last call, as JSON, in order.
    pub fn take_changes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.changes)
    }

    /// The answers that came since the last call, in order, each with the request's number and the operation's name.
    pub fn take_answers(&mut self) -> Vec<(u64, String, Result<String, String>)> {
        std::mem::take(&mut self.answers)
    }

    /// How many of its requests are not answered yet.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

impl Integration for SimulatedIntegration {
    fn changed(&mut self, event: String) {
        self.changes.push(event);
    }

    /// An answer to a number it did not ask is passed over.
    fn answered(&mut self, request: u64, answer: Result<String, String>) {
        if let Some(name) = self.waiting.remove(&request) {
            self.answers.push((request, name, answer));
        }
    }

    fn poll(&mut self) {
        while let Some((kind, name, input)) = self.to_send.pop_front() {
            let request = match kind {
                Kind::Command => self.host.command(name.clone(), input),
                Kind::Query => self.host.query(name.clone(), input),
            };
            self.waiting.insert(request, name);
        }
    }
}
