//! A made-up Web API player, for tests of the output `spotify-connect` here and in the programs that link it: the
//! devices and the players of made-up accounts, which answer the requests the output sends as the service's
//! player does, without a network. Its time passes when the test says ([`MadeUp::advance`]).

use crate::client::{Client, Clock};
use crate::http::{Exchange, Method, Request, Response};
use crate::limits::Limits;
use crate::sign_in::{App, Hosts};
use crate::tokens::{InMemory, Kept, TokenStore};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// How long every made-up item plays.
pub const LENGTH_MS: u64 = 180_000;

/// A device as an account's list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeUpDevice {
    /// None for a device the service names without one.
    pub id: Option<String>,
    pub name: String,
    pub restricted: bool,
    pub supports_volume: bool,
    pub volume: u8,
}

/// A device that takes commands and has a volume of 30.
pub fn device(id: &str, name: &str) -> MadeUpDevice {
    MadeUpDevice {
        id: Some(id.into()),
        name: name.into(),
        restricted: false,
        supports_volume: true,
        volume: 30,
    }
}

/// The player of an account.
#[derive(Debug, Clone, Default)]
pub struct Player {
    pub devices: Vec<MadeUpDevice>,
    /// The identifier of the device the account plays on.
    pub active: Option<String>,
    pub item: Option<String>,
    pub playing: bool,
    pub progress_ms: u64,
    /// `off`, `track` or `context`.
    pub repeat: String,
    pub shuffle: bool,
    /// Whether the account has the subscription that the player's commands need.
    pub premium: bool,
    /// What the service plays by itself after an item ends, and after how long; none for nothing.
    pub autoplay: Option<(String, u64)>,
    /// How many reads the player answers before it shows an item it was told to play.
    pub slow: u32,
    /// Whether a read of the player is answered that the service is not well.
    pub unwell: bool,
    /// How many reads after a play show its item, but not going yet.
    pub stale: u32,
    /// Whether the player, at an item's end, says that it goes on while its position stands at the end.
    pub ghost: bool,
    /// Whether the position stands still while the player says that it plays, as a stream that stalls.
    pub stalled: bool,
    /// How many commands of the player are answered that the service is not well before it takes one again.
    pub busy: u32,
    /// The item it was told to play, not shown yet, with the reads left.
    pending: Option<(String, u32)>,
}

#[derive(Default)]
struct Players {
    accounts: BTreeMap<String, Player>,
    /// What was asked, as `<account> <METHOD> <path and query>`.
    asked: Vec<String>,
}

/// The made-up service, shared by the clients of its accounts.
#[derive(Clone, Default)]
pub struct MadeUp(Arc<Mutex<Players>>);

/// The app the made-up accounts signed in to.
pub fn app() -> App {
    App {
        client_id: "madeUpClientId".into(),
        redirect: "http://127.0.0.1:8888/callback".into(),
    }
}

impl MadeUp {
    fn players(&self) -> MutexGuard<'_, Players> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds an account with the subscription the player needs, seeing these devices.
    pub fn account(&self, account: &str, devices: Vec<MadeUpDevice>) -> &Self {
        let player = Player {
            devices,
            repeat: "off".into(),
            premium: true,
            ..Player::default()
        };
        self.players().accounts.insert(account.into(), player);
        self
    }

    /// Does something with the player of an account, as its owner does in the service's app.
    pub fn with<T>(&self, account: &str, change: impl FnOnce(&mut Player) -> T) -> T {
        let mut players = self.players();
        change(
            players
                .accounts
                .get_mut(account)
                .expect("a made-up account"),
        )
    }

    /// What was asked so far, as `<account> <METHOD> <path and query>` without `/v1`.
    pub fn asked(&self) -> Vec<String> {
        self.players().asked.clone()
    }

    /// Lets this much time pass: what plays goes on, and an item that reaches its end ends, after which the
    /// player plays on by itself if it is so made.
    pub fn advance(&self, ms: u64) {
        for player in self.players().accounts.values_mut() {
            if !player.playing || player.item.is_none() || player.stalled {
                continue;
            }
            player.progress_ms += ms;
            if player.progress_ms < LENGTH_MS {
                continue;
            }
            let over = player.progress_ms - LENGTH_MS;
            if player.ghost {
                player.progress_ms = LENGTH_MS;
                continue;
            }
            match player.autoplay.take() {
                Some((next, after)) if over >= after => {
                    player.item = Some(next);
                    player.progress_ms = over - after;
                }
                Some(autoplay) => {
                    player.autoplay = Some(autoplay);
                    player.progress_ms = LENGTH_MS;
                }
                None => {
                    player.playing = false;
                    player.progress_ms = 0;
                }
            }
        }
    }

    /// The client of the account, signed in, asking this service.
    pub fn client(&self, account: &str, limits: Limits, clock: Clock) -> Client {
        let now = clock();
        let mut store = InMemory::default();
        let kept = Kept {
            access: format!("made-up-{account}"),
            access_until: now + 10 * 365 * 24 * 60 * 60,
            refresh: "made-up-refresh".into(),
            signed_in: now,
            scope: "user-read-playback-state user-modify-playback-state".into(),
            day_unsure: false,
            app: Some(app().client_id),
        };
        store
            .save(account, &kept.to_text())
            .expect("the memory keeps it");
        let hosts = Hosts {
            accounts: "https://accounts.example".into(),
            api: "https://api.example".into(),
        };
        Client::new(
            app(),
            hosts,
            account,
            self.exchange(),
            clock,
            Box::new(store),
            limits,
        )
    }

    fn exchange(&self) -> Exchange {
        let made_up = self.clone();
        Arc::new(move |request: &Request| Ok(made_up.answer(request)))
    }

    fn answer(&self, request: &Request) -> Response {
        let account = (request.headers.iter())
            .find(|(name, _)| name == "Authorization")
            .and_then(|(_, value)| value.strip_prefix("Bearer made-up-"))
            .map(str::to_owned);
        let asked = request.url.split_once("/v1").map_or("", |(_, asked)| asked);
        let (path, query) = asked.split_once('?').unwrap_or((asked, ""));
        let field = |name: &str| {
            (query.split('&'))
                .filter_map(|pair| pair.split_once('='))
                .find(|(field, _)| *field == name)
                .map(|(_, value)| value.to_owned())
        };
        let mut players = self.players();
        let method = match request.method {
            Method::Get => "GET",
            Method::Put => "PUT",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        };
        let Some(account) = account.filter(|account| players.accounts.contains_key(account)) else {
            return refusal(401, "The access token expired", None);
        };
        players.asked.push(format!("{account} {method} {asked}"));
        let player = players.accounts.get_mut(&account).expect("checked above");
        match (request.method, path) {
            (Method::Get, "/me/player/devices") => {
                let devices: Vec<Value> = (player.devices.iter())
                    .map(|device| described(device, player.active.as_deref()))
                    .collect();
                answer(200, &json!({ "devices": devices }))
            }
            (Method::Get, "/me/player") if player.unwell => {
                refusal(503, "Service unavailable", None)
            }
            (Method::Get, "/me/player") => {
                if let Some((item, reads)) = player.pending.take() {
                    match reads {
                        0 => player.item = Some(item),
                        _ => player.pending = Some((item, reads - 1)),
                    }
                }
                let device = (player.active.as_ref()).and_then(|active| {
                    (player.devices.iter()).find(|device| device.id.as_ref() == Some(active))
                });
                let (Some(device), Some(item)) = (device, player.item.as_ref()) else {
                    return answer(204, &Value::Null);
                };
                let stale = (player.stale > 0).then(|| player.stale -= 1);
                let id = item.rsplit(':').next().unwrap_or_default();
                answer(
                    200,
                    &json!({
                        "device": described(device, player.active.as_deref()),
                        "repeat_state": player.repeat,
                        "shuffle_state": player.shuffle,
                        "timestamp": 1_700_000_000_000_u64,
                        "progress_ms": player.progress_ms,
                        "is_playing": player.playing && stale.is_none(),
                        "currently_playing_type": "track",
                        "item": {
                            "uri": item,
                            "name": format!("Made-up {id}"),
                            "duration_ms": LENGTH_MS,
                            "artists": [{ "name": "Made-up Artist" }],
                            "album": { "name": "Made-up Album" },
                        },
                    }),
                )
            }
            (Method::Put, command) => {
                let Some(id) = field("device_id") else {
                    return refusal(400, "Missing device_id", None);
                };
                let Some(device) = (player.devices.iter_mut())
                    .find(|device| device.id.as_deref() == Some(id.as_str()))
                else {
                    return refusal(404, "Device not found", None);
                };
                if device.restricted {
                    return refusal(403, "Player command failed: Restricted device", None);
                }
                if !player.premium {
                    return refusal(
                        403,
                        "Player command failed: Premium required",
                        Some("PREMIUM_REQUIRED"),
                    );
                }
                if player.busy > 0 {
                    player.busy -= 1;
                    return refusal(503, "Service unavailable", None);
                }
                match command {
                    "/me/player/play" => {
                        let body: Option<Value> = (request.body.as_deref())
                            .and_then(|body| serde_json::from_str(body).ok());
                        match body {
                            Some(body) => {
                                let uri = body["uris"][0].as_str().unwrap_or_default().to_owned();
                                player.progress_ms = body["position_ms"].as_u64().unwrap_or(0);
                                player.active = Some(id);
                                player.playing = true;
                                match player.slow {
                                    0 => player.item = Some(uri),
                                    reads => player.pending = Some((uri, reads)),
                                }
                            }
                            None if player.item.is_some() => {
                                player.active = Some(id);
                                player.playing = true;
                            }
                            None => {
                                return refusal(
                                    404,
                                    "Player command failed: No active device found",
                                    None,
                                );
                            }
                        }
                    }
                    "/me/player/pause" if player.active.as_deref() == Some(id.as_str()) => {
                        player.playing = false;
                    }
                    "/me/player/pause" => {
                        return refusal(404, "Player command failed: No active device found", None);
                    }
                    "/me/player/volume" if !device.supports_volume => {
                        return refusal(
                            403,
                            "Player command failed: Cannot control device volume",
                            None,
                        );
                    }
                    "/me/player/volume" => {
                        device.volume = (field("volume_percent")
                            .and_then(|percent| percent.parse().ok()))
                        .unwrap_or(device.volume);
                    }
                    "/me/player/repeat" => player.repeat = field("state").unwrap_or_default(),
                    "/me/player/shuffle" => {
                        player.shuffle = field("state").as_deref() == Some("true")
                    }
                    _ => return refusal(404, "Service not found", None),
                }
                answer(204, &Value::Null)
            }
            _ => refusal(404, "Service not found", None),
        }
    }
}

fn described(device: &MadeUpDevice, active: Option<&str>) -> Value {
    json!({
        "id": device.id,
        "is_active": device.id.is_some() && device.id.as_deref() == active,
        "is_private_session": false,
        "is_restricted": device.restricted,
        "name": device.name,
        "type": "Speaker",
        "volume_percent": device.volume,
        "supports_volume": device.supports_volume,
    })
}

fn answer(status: u16, body: &Value) -> Response {
    Response {
        status,
        headers: Vec::new(),
        body: match body {
            Value::Null => Vec::new(),
            body => body.to_string().into_bytes(),
        },
    }
}

fn refusal(status: u16, message: &str, reason: Option<&str>) -> Response {
    let mut error = json!({ "status": status, "message": message });
    if let Some(reason) = reason {
        error["reason"] = json!(reason);
    }
    answer(status, &json!({ "error": error }))
}
