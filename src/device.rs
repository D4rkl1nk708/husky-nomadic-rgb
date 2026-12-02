//! Background worker that owns the HID handle.
//!
//! The UI thread never touches the device: it reads a [`Snapshot`] and pushes
//! [`Cmd`]s. Keeping the HID polling here also means a dead cable cannot freeze
//! the window.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::hid::Keyboard;
use crate::protocol::{effect_name, normalize_speed, ZoneInfo, ZoneState};
use crate::store::{Profile, ScheduleRule, Store};

#[derive(Debug)]
pub enum Cmd {
    WriteZone { zone: u8, state: ZoneState },
    ApplyProfile(String),
    SaveProfile { name: String },
    DeleteProfile(String),
    SetActiveProfile(String),
    SetApplyOnConnect(bool),
    SetSchedule(Vec<ScheduleRule>),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub text: String,
    pub ok: bool,
    /// Sent, but the link gave no confirmation: not a success, not a failure.
    pub warn: bool,
    pub age: Instant,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub connected: bool,
    pub pid: Option<u16>,
    pub wireless: bool,
    pub zones: Vec<ZoneInfo>,
    pub states: BTreeMap<u8, ZoneState>,
    pub profiles: Vec<String>,
    pub active_profile: String,
    pub apply_on_connect: bool,
    pub schedule: Vec<ScheduleRule>,
    pub data_dir: String,
    pub message: Option<Message>,
    pub error: Option<String>,
    /// Link accepts writes but never answers reads (2.4 GHz / bluetooth on this model).
    pub blind: bool,
}

impl Snapshot {
    pub fn zone(&self, id: u8) -> Option<&ZoneInfo> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn state(&self, id: u8) -> Option<&ZoneState> {
        self.states.get(&id)
    }
}

pub struct DeviceHandle {
    shared: Arc<Mutex<Snapshot>>,
    tx: Sender<Cmd>,
}

impl DeviceHandle {
    pub fn spawn() -> Self {
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let (tx, rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("nomadic-device".into())
            .spawn(move || worker_loop(worker_shared, rx))
            .expect("failed to spawn device worker");
        Self { shared, tx }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

struct Worker {
    store: Store,
    keyboard: Option<Keyboard>,
    zones: Vec<ZoneInfo>,
    states: BTreeMap<u8, ZoneState>,
    snapshot: Snapshot,
    last_rule_key: String,
}

fn worker_loop(shared: Arc<Mutex<Snapshot>>, rx: Receiver<Cmd>) {
    let mut worker = Worker {
        store: Store::load(),
        keyboard: None,
        zones: Vec::new(),
        states: BTreeMap::new(),
        snapshot: Snapshot::default(),
        last_rule_key: String::new(),
    };
    worker.publish_to(&shared);
    worker.tick();
    worker.publish_to(&shared);

    let mut last_maintenance = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(Cmd::Shutdown) => break,
            Ok(cmd) => {
                worker.handle(cmd);
                worker.publish_to(&shared);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if last_maintenance.elapsed() >= Duration::from_secs(2) {
            last_maintenance = Instant::now();
            worker.maintain();
            worker.publish_to(&shared);
        }
    }
}

impl Worker {
    fn publish_to(&mut self, shared: &Arc<Mutex<Snapshot>>) {
        self.snapshot.store_view(
            &self.store,
            self.keyboard.as_ref(),
            &self.zones,
            &self.states,
        );
        if let Ok(mut guard) = shared.lock() {
            *guard = self.snapshot.clone();
        }
    }

    fn connect(&mut self) {
        if self.keyboard.is_some() {
            return;
        }
        #[cfg(debug_assertions)]
        if std::env::var("NOMADIC_DEMO").is_ok() {
            self.demo_state();
            return;
        }
        let Some(keyboard) = Keyboard::open() else {
            self.snapshot.error = Some("teclado não encontrado (conecte pelo cabo USB)".into());
            return;
        };
        self.snapshot.error = None;
        self.zones = keyboard.zones();
        if self.zones.is_empty() && !keyboard.is_wireless() {
            // cabo conectado mas a leitura falhou: nada a fazer
        }
        self.states.clear();
        for zone in &self.zones {
            if let Some(state) = keyboard.read_zone(zone.id) {
                self.states.insert(zone.id, state);
            }
        }
        let wireless = keyboard.is_wireless();
        self.keyboard = Some(keyboard);

        if self.zones.is_empty() {
            // O link aceita escrita mas não responde leitura: seguimos com as zonas
            // conhecidas deste modelo e gravamos sem confirmação.
            self.zones = vec![
                ZoneInfo {
                    id: 1,
                    kind: 4,
                    fps: 33,
                    rows: 6,
                    cols: 15,
                    effects_raw: (0..=18).collect(),
                    effects: vec![
                        1, 2, 5, 11, 4, 9, 6, 3, 10, 20, 21, 22, 26, 24, 25, 27, 28, 29,
                    ],
                    source: "sem confirmação",
                },
                ZoneInfo {
                    id: 4,
                    kind: 4,
                    fps: 33,
                    rows: 1,
                    cols: 16,
                    effects_raw: vec![0, 2, 1],
                    effects: vec![0, 2, 1],
                    source: "sem confirmação",
                },
            ];
            self.snapshot.blind = true;
            // sem leitura, a referencia passa a ser o perfil ativo
            if let Some(profile) = self.store.find(&self.store.settings.active_profile) {
                for (key, state) in &profile.zones {
                    if let Ok(zone) = key.parse::<u8>() {
                        if self.zones.iter().any(|z| z.id == zone) {
                            self.states.insert(zone, state.clone());
                        }
                    }
                }
            }
            self.snapshot.error = Some(if wireless {
                "conectado pelo receptor 2.4 GHz — sem leitura e sem confirmação: o RGB deste modelo só é configurável pelo cabo USB"
                    .into()
            } else {
                "link sem leitura — as alterações são enviadas sem confirmação".into()
            });
            return;
        }
        if self.store.settings.apply_on_connect {
            let active = self.store.settings.active_profile.clone();
            if let Some(profile) = self.store.find(&active).cloned() {
                self.apply(&profile, true);
            }
        }
    }

    fn tick(&mut self) {
        self.connect();
    }

    /// Estado sintético para desenvolver a interface sem o teclado (só em debug).
    #[cfg(debug_assertions)]
    fn demo_state(&mut self) {
        use crate::protocol::{ZoneInfo, ZoneState};
        self.zones = vec![
            ZoneInfo {
                id: 1,
                kind: 4,
                fps: 33,
                rows: 6,
                cols: 15,
                effects_raw: (0..=18).collect(),
                effects: vec![
                    1, 2, 5, 11, 4, 9, 6, 3, 10, 20, 21, 22, 26, 24, 25, 27, 28, 29,
                ],
                source: "demo",
            },
            ZoneInfo {
                id: 4,
                kind: 4,
                fps: 33,
                rows: 1,
                cols: 16,
                effects_raw: vec![0, 2, 1],
                effects: vec![0, 2, 1],
                source: "demo",
            },
        ];
        self.states.insert(
            1,
            ZoneState {
                effect: 5,
                flag: 0,
                speed: 2,
                brightness: 150,
                colors: vec![crate::protocol::Rgb::new(255, 0, 0)],
            },
        );
        self.states.insert(
            4,
            ZoneState {
                effect: 2,
                flag: 0,
                speed: 2,
                brightness: 70,
                colors: vec![crate::protocol::Rgb::new(255, 255, 255)],
            },
        );
    }

    fn maintain(&mut self) {
        self.connect();
        let Some(keyboard) = self.keyboard.as_ref() else {
            return;
        };
        // cheap liveness probe: if the cable is gone the read fails
        if self.snapshot.blind {
            return;
        }
        let alive = self
            .zones
            .first()
            .map(|z| keyboard.read_zone(z.id).is_some())
            .unwrap_or(true);
        if !alive {
            self.keyboard = None;
            self.zones.clear();
            self.states.clear();
            self.snapshot.error = Some("conexão perdida — reconectando".into());
            return;
        }
        for zone in &self.zones {
            if let Some(state) = keyboard.read_zone(zone.id) {
                self.states.insert(zone.id, state);
            }
        }
        self.apply_schedule();
    }

    fn apply_schedule(&mut self) {
        let Some(rule) = self.store.rule_for_now().cloned() else {
            return;
        };
        let key = format!("{}|{}|{}", rule.name, rule.profile, bucket_now());
        if key == self.last_rule_key {
            return;
        }
        if self.store.settings.active_profile == rule.profile {
            self.last_rule_key = key;
            return;
        }
        let Some(profile) = self.store.find(&rule.profile).cloned() else {
            return;
        };
        self.store.settings.active_profile = profile.name.clone();
        self.store.save_settings();
        self.apply(&profile, false);
        self.last_rule_key = key;
        self.message(
            format!("regra \"{}\": perfil {}", rule.name, profile.name),
            true,
        );
    }

    fn apply(&mut self, profile: &Profile, quiet: bool) {
        let Some(keyboard) = self.keyboard.as_ref() else {
            self.message("teclado desconectado".into(), false);
            return;
        };
        let mut ok = true;
        let mut mismatches: Vec<String> = Vec::new();
        for (zone_key, state) in &profile.zones {
            let Ok(zone) = zone_key.parse::<u8>() else {
                continue;
            };
            if !self.zones.iter().any(|z| z.id == zone) {
                continue;
            }
            if self.snapshot.blind {
                ok &= keyboard.write_zone_blind(zone, state);
            } else {
                ok &= keyboard.write_zone(zone, state);
            }
            if self.snapshot.blind {
                continue;
            }
            if let Some(read_back) = keyboard.read_zone(zone) {
                if read_back.effect != state.effect {
                    mismatches.push(format!(
                        "zona {zone}: teclado manteve \"{}\"",
                        effect_name(read_back.effect)
                    ));
                } else if read_back.brightness != state.brightness {
                    mismatches.push(format!("zona {zone}: brilho {}", read_back.brightness));
                }
                self.states.insert(zone, read_back);
            }
        }
        if !quiet {
            let text = if !ok {
                "alguma escrita não foi confirmada pelo teclado".to_string()
            } else if !mismatches.is_empty() {
                mismatches.join(" · ")
            } else {
                format!("perfil \"{}\" aplicado", profile.name)
            };
            self.message(text, ok);
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Shutdown => {}
            Cmd::WriteZone { zone, state } => {
                let blind = self.snapshot.blind;
                let Some(keyboard) = self.keyboard.as_ref() else {
                    self.message("teclado desconectado".into(), false);
                    return;
                };
                let requested = state.normalized();
                if blind {
                    let sent = keyboard.write_zone_blind(zone, &requested);
                    if sent {
                        // O transporte aceitou; nada garante que o teclado aplicou.
                        self.warning(
                            "pacote enviado — este link não confirma, então o app não sabe se o teclado mudou. Se não mudar, use o cabo USB."
                                .into(),
                        );
                    } else {
                        self.message("o receptor recusou o pacote".into(), false);
                    }
                    return;
                }
                let ok = keyboard.write_zone(zone, &requested);
                if let Some(read_back) = keyboard.read_zone(zone) {
                    let mut note = String::new();
                    if read_back.effect != requested.effect {
                        note = format!("teclado manteve \"{}\"", effect_name(read_back.effect));
                    } else if read_back.brightness != requested.brightness {
                        note = format!("teclado ajustou o brilho para {}", read_back.brightness);
                    } else if normalize_speed(read_back.effect, read_back.speed)
                        != normalize_speed(requested.effect, requested.speed)
                    {
                        note = "o firmware ignorou a velocidade e manteve a anterior".into();
                    }
                    self.states.insert(zone, read_back);
                    if !ok {
                        self.message("o teclado não confirmou a escrita".into(), false);
                    } else if note.is_empty() {
                        self.message("gravado no teclado".into(), true);
                    } else {
                        self.message(note, true);
                    }
                } else {
                    self.message("sem resposta do teclado".into(), false);
                }
            }
            Cmd::ApplyProfile(name) => {
                let Some(profile) = self.store.find(&name).cloned() else {
                    self.message(format!("perfil \"{name}\" não existe"), false);
                    return;
                };
                self.store.settings.active_profile = profile.name.clone();
                self.store.save_settings();
                self.apply(&profile, false);
            }
            Cmd::SaveProfile { name } => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    self.message("nome do perfil vazio".into(), false);
                    return;
                }
                let mut profile = Profile {
                    name: name.clone(),
                    zones: BTreeMap::new(),
                };
                for zone in &self.zones {
                    // copy from the keyboard, which is the source of truth
                    let state = self
                        .keyboard
                        .as_ref()
                        .and_then(|k| k.read_zone(zone.id))
                        .or_else(|| self.states.get(&zone.id).cloned());
                    if let Some(state) = state {
                        profile.zones.insert(zone.id.to_string(), state);
                    }
                }
                self.store.upsert(profile);
                self.store.settings.active_profile = name.clone();
                self.store.save_profiles();
                self.store.save_settings();
                self.message(format!("perfil \"{name}\" salvo"), true);
            }
            Cmd::DeleteProfile(name) => {
                if self.store.delete(&name) {
                    self.store.save_profiles();
                    self.store.save_settings();
                    self.message(format!("perfil \"{name}\" removido"), true);
                } else {
                    self.message("não é possível remover o último perfil".into(), false);
                }
            }
            Cmd::SetActiveProfile(name) => {
                if self.store.find(&name).is_some() {
                    self.store.settings.active_profile = name;
                    self.store.save_settings();
                }
            }
            Cmd::SetApplyOnConnect(value) => {
                self.store.settings.apply_on_connect = value;
                self.store.save_settings();
            }
            Cmd::SetSchedule(rules) => {
                self.store.settings.schedule = rules;
                self.store.save_settings();
                self.last_rule_key.clear();
                self.message("regras salvas".into(), true);
            }
        }
    }

    fn message(&mut self, text: String, ok: bool) {
        self.snapshot.message = Some(Message {
            text: text.clone(),
            ok,
            warn: false,
            age: Instant::now(),
        });
        if !ok {
            self.snapshot.error = Some(text);
        }
    }

    /// For "sent, but nothing proved it landed" — never shown as success.
    fn warning(&mut self, text: String) {
        self.snapshot.message = Some(Message {
            text,
            ok: false,
            warn: true,
            age: Instant::now(),
        });
    }
}

/// Changes every 10 minutes so a rule re-applies if the firmware forgets.
fn bucket_now() -> u32 {
    let now = crate::store::chrono_like::now();
    (now.weekday as u32) * 1440 + (now.minutes_from_midnight as u32 / 10)
}

impl Snapshot {
    fn store_view(
        &mut self,
        store: &Store,
        keyboard: Option<&Keyboard>,
        zones: &[ZoneInfo],
        states: &BTreeMap<u8, ZoneState>,
    ) {
        self.connected = keyboard.is_some();
        self.pid = keyboard.map(|k| k.pid);
        self.wireless = keyboard.map(|k| k.is_wireless()).unwrap_or(false);
        self.zones = zones.to_vec();
        self.states = states.clone();
        self.profiles = store.profile_names();
        self.active_profile = store.settings.active_profile.clone();
        self.apply_on_connect = store.settings.apply_on_connect;
        self.schedule = store.settings.schedule.clone();
        self.data_dir = store.data_dir_display();
        if self.connected && !self.wireless {
            self.error = None;
        }
    }
}
