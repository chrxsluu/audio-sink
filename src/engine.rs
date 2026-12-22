use crate::settings::{OutputChoice, Settings};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const SAVE_GAP: Duration = Duration::from_secs(1);

pub const RETRY_SCHEDULE: [Duration; 4] =
    [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Startup,
    DeviceAdded { id: String, name: String },
    DeviceRemoved { id: String },
    Opened { id: String },
    OpenFailed { id: String },
    DeviceRenamed { id: String, name: String },
    SetBluetoothClassBackup(Option<crate::speaker_class::ClassValues>),
    Closed { id: String },
    Switch { id: String },
    Connect { id: String },
    Disconnect,
    SetVolume { id: String, volume: u8 },
    ToggleMute,
    SetOutput { id: String, output: Option<OutputChoice> },
    SetLoudness { id: String, on: bool },
    SetSwitches { start_with_windows: bool, allow_incoming: bool, reconnect: bool, fix_silence: bool },
    Radio { on: bool },
    Suspend,
    Resume,
    Tick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Listen { id: String },
    Open { id: String },
    Close { id: String },
    ApplyOutput { id: String, output: Option<OutputChoice> },
    ApplyVolume { id: String, volume: u8 },
    Save,
    SetStartup { enabled: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Playing,
    Switching { to: String },
    Reconnecting { attempt: u8 },
    Resuming,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Conn {
    Listening,
    Opening,
    Open,
}

struct Retry {
    id: String,
    attempt: usize,
    due: Option<Instant>,
}

pub struct Engine {
    settings: Settings,
    present: BTreeMap<String, String>,
    conns: BTreeMap<String, Conn>,
    requested_close: BTreeSet<String>,
    playing: Option<String>,
    switch_from: Option<String>,
    activity: Activity,
    retry: Option<Retry>,
    startup_open: Option<String>,
    startup_attempt: Option<String>,
    last_save: Option<Instant>,
    save_pending: bool,
    resume_target: Option<String>,
    muted: Option<String>,
    radio_on: bool,
    started: bool,
}

impl Engine {
    pub fn new(settings: Settings) -> Self {
        Engine {
            settings,
            present: BTreeMap::new(),
            conns: BTreeMap::new(),
            requested_close: BTreeSet::new(),
            playing: None,
            switch_from: None,
            activity: Activity::Idle,
            retry: None,
            startup_open: None,
            startup_attempt: None,
            last_save: None,
            save_pending: false,
            resume_target: None,
            muted: None,
            radio_on: true,
            started: false,
        }
    }

    pub fn step(&mut self, input: Input, now: Instant) -> Vec<Effect> {
        let mut fx = Vec::new();
        match input {
            Input::Startup => self.startup_attempt = self.start(&mut fx),
            Input::DeviceAdded { id, name } => {
                let entry = self.settings.devices.entry(id.clone()).or_default();
                if entry.name != name {
                    entry.name = name.clone();
                    fx.push(Effect::Save);
                }
                self.present.insert(id.clone(), name);
                if self.startup_open.as_deref() == Some(id.as_str()) && self.playing.is_none() {
                    self.startup_open = None;
                    self.open(&id, &mut fx);
                    self.startup_attempt = Some(id.clone());
                } else {
                    self.listen_all(&mut fx);
                }
            }
            Input::SetBluetoothClassBackup(backup) => {
                self.settings.bluetooth_class_backup = backup;
                fx.push(Effect::Save);
            }
            Input::DeviceRenamed { id, name } => {
                if let Some(present) = self.present.get_mut(&id).filter(|n| **n != name) {
                    present.clone_from(&name);
                    self.settings.devices.entry(id).or_default().name = name;
                    fx.push(Effect::Save);
                }
            }
            Input::DeviceRemoved { id } => {
                self.present.remove(&id);
                let opening = self.conns.get(&id) == Some(&Conn::Opening);
                self.close(&id, &mut fx);
                if self.retry.as_ref().is_some_and(|r| r.id == id) {
                    self.retry = None;
                    self.activity = Activity::Idle;
                }
                if self.playing.as_deref() == Some(id.as_str()) {
                    self.playing = None;
                    self.activity = Activity::Idle;
                    self.listen_all(&mut fx);
                } else if self.switching_to(&id) {
                    self.switch_from = None;
                    self.activity = Activity::Playing;
                } else if opening && self.playing.is_none() {
                    if self.retry.is_none() {
                        self.activity = Activity::Idle;
                    }
                    self.listen_all(&mut fx);
                }
            }
            Input::Opened { id } => self.opened(id, &mut fx),
            Input::OpenFailed { id } => {
                self.conns.remove(&id);
                let cancelled = !self.requested_close.insert(id.clone());
                fx.push(Effect::Close { id: id.clone() });
                if self.switching_to(&id) {
                    self.switch_from = None;
                    self.activity = Activity::Playing;
                } else if self.startup_attempt.as_deref() == Some(id.as_str()) {
                    self.startup_attempt = None;
                    self.listen_all(&mut fx);
                } else if self.playing.is_none() && !cancelled {
                    self.schedule_retry(&id, now);
                    self.listen_all(&mut fx);
                }
            }
            Input::Closed { id } => {
                if self.requested_close.remove(&id) {
                    return fx;
                }
                self.conns.remove(&id);
                if self.playing.as_deref() == Some(id.as_str()) {
                    self.playing = None;
                    self.activity = Activity::Idle;
                    if self.settings.reconnect {
                        self.retry = Some(Retry { id: id.clone(), attempt: 0, due: None });
                        self.schedule_retry(&id, now);
                    }
                    self.listen_all(&mut fx);
                }
            }
            Input::Switch { id } => match self.playing.clone() {
                Some(from) if from != id => {
                    self.switch_from = Some(from);
                    self.activity = Activity::Switching { to: id.clone() };
                    self.open(&id, &mut fx);
                }
                Some(_) => {}
                None => self.connect(&id, &mut fx),
            },
            Input::Connect { id } => {
                if self.playing.is_none() {
                    self.connect(&id, &mut fx);
                }
            }
            Input::Disconnect => {
                self.settings.disconnected = true;
                self.startup_open = None;
                self.resume_target = None;
                self.close_all(&mut fx);
                fx.push(Effect::Save);
            }
            Input::ToggleMute => {
                self.muted = if self.muted.is_some() { None } else { self.mute_target().map(str::to_string) };
                if let Some(id) = self.playing.clone() {
                    let volume = self.volume(&id);
                    fx.push(Effect::ApplyVolume { id, volume });
                }
            }
            Input::SetVolume { id, volume } => {
                self.muted.take_if(|m| *m == id);
                self.settings.devices.entry(id.clone()).or_default().volume = volume;
                if self.playing.as_deref() == Some(id.as_str()) {
                    fx.push(Effect::ApplyVolume { id, volume });
                }
                self.save_pending = true;
                self.flush_save(now, &mut fx);
            }
            Input::SetOutput { id, output } => {
                self.settings.devices.entry(id.clone()).or_default().output = output.clone();
                if self.playing.as_deref() == Some(id.as_str()) {
                    fx.push(Effect::ApplyOutput { id, output });
                }
                fx.push(Effect::Save);
            }
            Input::SetLoudness { id, on } => {
                self.settings.devices.entry(id).or_default().even_loudness = on;
                fx.push(Effect::Save);
            }
            Input::SetSwitches { start_with_windows, allow_incoming, reconnect, fix_silence } => {
                let s = &mut self.settings;
                let startup_changed = s.start_with_windows != start_with_windows;
                let incoming_changed = s.allow_incoming != allow_incoming;
                s.start_with_windows = start_with_windows;
                s.allow_incoming = allow_incoming;
                s.reconnect = reconnect;
                s.fix_silence = fix_silence;
                fx.push(Effect::Save);
                if startup_changed {
                    fx.push(Effect::SetStartup { enabled: start_with_windows });
                }
                if incoming_changed && !allow_incoming {
                    let listeners: Vec<String> =
                        self.conns.iter().filter(|(_, c)| **c == Conn::Listening).map(|(i, _)| i.clone()).collect();
                    for id in listeners {
                        self.close(&id, &mut fx);
                    }
                } else if incoming_changed {
                    self.listen_all(&mut fx);
                }
            }
            Input::Radio { on: false } => {
                self.radio_on = false;
                self.conns.clear();
                self.requested_close.clear();
                self.playing = None;
                self.switch_from = None;
                self.retry = None;
                self.activity = Activity::Idle;
                self.ignore_closes();
            }
            Input::Radio { on: true } if !self.radio_on => {
                self.radio_on = true;
                self.requested_close.clear();
                self.start(&mut fx);
            }
            Input::Radio { on: true } => {}
            Input::Suspend => {
                if std::mem::take(&mut self.save_pending) {
                    self.last_save = Some(now);
                    fx.push(Effect::Save);
                }
                self.resume_target = self.playing.take();
                self.close_all(&mut fx);
            }
            Input::Resume => {
                self.muted = None;
                self.listen_all(&mut fx);
                if let Some(id) = self.resume_target.take() {
                    self.activity = Activity::Resuming;
                    self.open(&id, &mut fx);
                }
            }
            Input::Tick => {
                self.flush_save(now, &mut fx);
                if let Some(r) = self.retry.as_mut()
                    && r.due.is_some_and(|d| d <= now)
                {
                    r.due = None;
                    let id = r.id.clone();
                    if self.playing.is_none() {
                        self.open(&id, &mut fx);
                    }
                }
            }
        }
        if self.muted.is_some() && self.muted.as_deref() != self.mute_target() {
            self.muted = None;
        }
        fx
    }

    pub fn volume(&self, id: &str) -> u8 {
        if self.muted() == Some(id) { 0 } else { self.settings.devices.get(id).map_or(100, |d| d.volume) }
    }

    pub fn even_loudness(&self, id: &str) -> bool {
        self.settings.devices.get(id).is_some_and(|d| d.even_loudness)
    }

    pub fn muted(&self) -> Option<&str> {
        self.muted.as_deref()
    }

    pub fn mute_target(&self) -> Option<&str> {
        self.playing.as_deref().or(self.retry.as_ref().map(|r| r.id.as_str())).or(self.resume_target.as_deref())
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn playing(&self) -> Option<&str> {
        self.playing.as_deref()
    }

    pub fn activity(&self) -> &Activity {
        &self.activity
    }

    pub fn radio_on(&self) -> bool {
        self.radio_on
    }

    pub fn devices(&self) -> impl Iterator<Item = (&str, &str)> {
        let mut rows: Vec<(&str, &str)> = self.present.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
        rows.sort_by_key(|(_, name)| name.to_lowercase());
        rows.into_iter()
    }

    fn connect(&mut self, id: &str, fx: &mut Vec<Effect>) {
        if std::mem::take(&mut self.settings.disconnected) {
            fx.push(Effect::Save);
        }
        let others: Vec<String> =
            self.conns.iter().filter(|(i, c)| **c == Conn::Opening && *i != id).map(|(i, _)| i.clone()).collect();
        for other in &others {
            self.close(other, fx);
        }
        if self.retry.take_if(|r| r.id != id).is_some() || !others.is_empty() {
            self.activity = Activity::Idle;
        }
        self.open(id, fx);
    }

    fn switching_to(&self, id: &str) -> bool {
        matches!(&self.activity, Activity::Switching { to } if to == id)
    }

    fn start(&mut self, fx: &mut Vec<Effect>) -> Option<String> {
        self.started = true;
        self.activity = Activity::Idle;
        self.listen_all(fx);
        let last = self.settings.last_device.clone().filter(|_| !self.settings.disconnected)?;
        if self.present.contains_key(&last) {
            self.open(&last, fx);
            Some(last)
        } else {
            self.startup_open = Some(last);
            None
        }
    }

    fn listen_all(&mut self, fx: &mut Vec<Effect>) {
        let s = &self.settings;
        if !self.started || !s.allow_incoming || s.disconnected || self.playing.is_some() || !self.radio_on {
            return;
        }
        let ids: Vec<String> = self
            .present
            .keys()
            .filter(|id| !self.conns.contains_key(*id))
            .cloned()
            .collect();
        for id in ids {
            self.requested_close.remove(&id);
            self.conns.insert(id.clone(), Conn::Listening);
            fx.push(Effect::Listen { id });
        }
    }

    fn open(&mut self, id: &str, fx: &mut Vec<Effect>) {
        self.startup_attempt = None;
        self.requested_close.remove(id);
        self.conns.insert(id.to_string(), Conn::Opening);
        fx.push(Effect::Open { id: id.to_string() });
    }

    fn close(&mut self, id: &str, fx: &mut Vec<Effect>) {
        if self.conns.remove(id).is_some() {
            self.requested_close.insert(id.to_string());
            fx.push(Effect::Close { id: id.to_string() });
        }
    }

    fn close_all(&mut self, fx: &mut Vec<Effect>) {
        self.playing = None;
        self.switch_from = None;
        self.retry = None;
        self.activity = Activity::Idle;
        let ids: Vec<String> = self.conns.keys().cloned().collect();
        for id in ids {
            self.close(&id, fx);
        }
    }

    fn ignore_closes(&mut self) {
        self.requested_close.extend(self.present.keys().cloned());
    }

    fn flush_save(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        if self.save_pending && self.last_save.is_none_or(|at| now >= at + SAVE_GAP) {
            self.save_pending = false;
            self.last_save = Some(now);
            fx.push(Effect::Save);
        }
    }

    fn schedule_retry(&mut self, id: &str, now: Instant) {
        if !self.radio_on || self.settings.disconnected {
            return;
        }
        let retry = self.retry.get_or_insert(Retry { id: id.to_string(), attempt: 0, due: None });
        if retry.id != id {
            return;
        }
        if retry.attempt >= RETRY_SCHEDULE.len() {
            self.retry = None;
            self.activity = Activity::Idle;
            return;
        }
        retry.due = Some(now + RETRY_SCHEDULE[retry.attempt]);
        retry.attempt += 1;
        self.activity = Activity::Reconnecting { attempt: retry.attempt as u8 };
    }

    fn opened(&mut self, id: String, fx: &mut Vec<Effect>) {
        if self.switching_to(&id) {
            if let Some(from) = self.switch_from.take() {
                self.close(&from, fx);
            }
        } else if self.playing.as_deref() == Some(id.as_str()) {
            return;
        } else if self.playing.is_some() || self.settings.disconnected || self.requested_close.contains(&id) {
            self.conns.remove(&id);
            self.requested_close.insert(id.clone());
            fx.push(Effect::Close { id });
            return;
        }
        self.conns.insert(id.clone(), Conn::Open);
        self.playing = Some(id.clone());
        self.activity = Activity::Playing;
        self.retry = None;
        self.startup_open = None;
        self.startup_attempt = None;
        self.settings.last_device = Some(id.clone());
        let others: Vec<String> = self.conns.keys().filter(|k| **k != id).cloned().collect();
        for other in others {
            self.close(&other, fx);
        }
        let device = self.settings.devices.entry(id.clone()).or_default();
        let output = device.output.clone();
        let volume = self.volume(&id);
        fx.push(Effect::ApplyOutput { id: id.clone(), output });
        fx.push(Effect::ApplyVolume { id, volume });
        fx.push(Effect::Save);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::OutputChoice;

    fn id(s: &str) -> String {
        s.to_string()
    }
    fn listen(s: &str) -> Effect {
        Effect::Listen { id: id(s) }
    }
    fn open(s: &str) -> Effect {
        Effect::Open { id: id(s) }
    }
    fn close(s: &str) -> Effect {
        Effect::Close { id: id(s) }
    }

    struct T {
        e: Engine,
        base: Instant,
    }

    impl T {
        fn with(settings: Settings) -> T {
            let mut t = T { e: Engine::new(settings), base: Instant::now() };
            for (i, n) in [("fire", "Fire TV Stick 4K"), ("phone", "iPhone"), ("tab", "Pixel Tablet")] {
                t.go(Input::DeviceAdded { id: id(i), name: id(n) });
            }
            t
        }
        fn new() -> T {
            T::with(Settings::default())
        }
        fn go(&mut self, input: Input) -> Vec<Effect> {
            self.at(0, input)
        }
        fn at(&mut self, secs: u64, input: Input) -> Vec<Effect> {
            self.e.step(input, self.base + Duration::from_secs(secs))
        }
        fn playing_fire(&mut self) {
            self.go(Input::Startup);
            self.go(Input::Opened { id: id("fire") });
        }
    }

    fn settings_with(f: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = Settings::default();
        f(&mut s);
        s
    }

    #[test]
    fn startup_listens_and_opens_last() {
        let mut t = T::with(settings_with(|s| s.last_device = Some(id("fire"))));
        let fx = t.go(Input::Startup);
        for d in ["phone", "tab"] {
            assert!(fx.contains(&listen(d)), "{fx:?}");
        }
        assert!(fx.contains(&open("fire")), "{fx:?}");
    }

    #[test]
    fn a_failed_startup_open_waits_quietly_instead_of_reconnecting() {
        let mut t = T::with(settings_with(|s| s.last_device = Some(id("fire"))));
        t.go(Input::Startup);
        t.go(Input::OpenFailed { id: id("fire") });
        assert_eq!(*t.e.activity(), Activity::Idle);
        assert!(!t.at(3, Input::Tick).contains(&open("fire")));
    }

    #[test]
    fn a_connect_failing_after_bluetooth_turns_off_does_not_retry() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Closed { id: id("fire") });
        t.go(Input::Radio { on: false });
        t.go(Input::OpenFailed { id: id("fire") });
        assert_eq!(*t.e.activity(), Activity::Idle);
        for secs in [3, 10, 30, 60] {
            assert!(!t.at(secs, Input::Tick).contains(&open("fire")), "{secs}");
        }
    }

    #[test]
    fn dragging_volume_saves_at_most_once_a_second_and_keeps_the_last_value() {
        let mut t = T::new();
        t.playing_fire();
        let base = t.base;
        let saves = (0..20u64)
            .map(|i| t.e.step(Input::SetVolume { id: id("fire"), volume: 50 + i as u8 }, base + Duration::from_millis(i * 40)))
            .filter(|fx| fx.contains(&Effect::Save))
            .count();
        assert_eq!(saves, 1);
        assert!(t.e.step(Input::Tick, base + Duration::from_millis(1_100)).contains(&Effect::Save));
        assert_eq!(t.e.settings().devices["fire"].volume, 69);
        assert!(!t.e.step(Input::Tick, base + Duration::from_millis(2_200)).contains(&Effect::Save));
    }

    #[test]
    fn a_renamed_device_keeps_its_connection_and_shows_the_new_name() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.go(Input::DeviceRenamed { id: id("fire"), name: id("Living Room TV") });
        assert_eq!(fx, vec![Effect::Save]);
        assert_eq!(t.e.settings().devices["fire"].name, "Living Room TV");
        assert!(t.e.devices().any(|(d, name)| d == "fire" && name == "Living Room TV"));
        assert_eq!(t.e.playing(), Some("fire"));
    }

    #[test]
    fn bluetooth_coming_back_retries_the_last_device_on_schedule() {
        let mut t = T::with(settings_with(|s| s.last_device = Some(id("fire"))));
        t.go(Input::Startup);
        t.go(Input::Radio { on: false });
        assert!(t.go(Input::Radio { on: true }).contains(&open("fire")));
        t.go(Input::OpenFailed { id: id("fire") });
        assert_eq!(*t.e.activity(), Activity::Reconnecting { attempt: 1 });
    }

    #[test]
    fn suspending_writes_a_pending_volume_save() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::SetVolume { id: id("fire"), volume: 40 });
        t.go(Input::SetVolume { id: id("fire"), volume: 41 });
        assert!(t.go(Input::Suspend).contains(&Effect::Save));
    }

    #[test]
    fn the_original_bluetooth_class_is_remembered_and_saved() {
        let mut t = T::new();
        let original = crate::speaker_class::ClassValues { major: Some(1), minor: Some(4) };
        assert_eq!(t.go(Input::SetBluetoothClassBackup(Some(original))), vec![Effect::Save]);
        assert_eq!(t.e.settings().bluetooth_class_backup, Some(original));
    }

    #[test]
    fn startup_opens_last_when_it_appears_later() {
        let mut e = Engine::new(settings_with(|s| s.last_device = Some(id("fire"))));
        let now = Instant::now();
        assert!(!e.step(Input::Startup, now).contains(&open("fire")));
        let fx = e.step(Input::DeviceAdded { id: id("fire"), name: id("Fire TV Stick 4K") }, now);
        assert!(fx.contains(&open("fire")), "{fx:?}");
    }

    #[test]
    fn opened_closes_other_listeners_and_applies_volume() {
        let mut t = T::with(settings_with(|s| {
            s.devices.entry(id("fire")).or_default().volume = 70;
        }));
        t.go(Input::Startup);
        let fx = t.go(Input::Opened { id: id("fire") });
        assert!(fx.contains(&close("phone")) && fx.contains(&close("tab")), "{fx:?}");
        assert!(fx.contains(&Effect::ApplyVolume { id: id("fire"), volume: 70 }));
        assert!(fx.contains(&Effect::Save));
        assert_eq!(t.e.playing(), Some("fire"));
        assert_eq!(t.e.settings().last_device.as_deref(), Some("fire"));
        assert_eq!(t.e.activity(), &Activity::Playing);
    }

    #[test]
    fn incoming_while_playing_is_refused() {
        let mut t = T::new();
        t.playing_fire();
        assert_eq!(t.go(Input::Opened { id: id("phone") }), vec![close("phone")]);
        assert_eq!(t.e.playing(), Some("fire"));
    }

    #[test]
    fn switch_opens_new_before_closing_old() {
        let mut t = T::new();
        t.playing_fire();
        assert_eq!(t.go(Input::Switch { id: id("phone") }), vec![open("phone")]);
        assert_eq!(t.e.activity(), &Activity::Switching { to: id("phone") });
        let fx = t.go(Input::Opened { id: id("phone") });
        assert!(fx.contains(&close("fire")), "{fx:?}");
        assert_eq!(t.e.playing(), Some("phone"));
        assert_eq!(t.go(Input::Closed { id: id("fire") }), vec![]);
        assert_eq!(t.e.activity(), &Activity::Playing);
    }

    #[test]
    fn failed_switch_keeps_old() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Switch { id: id("phone") });
        let fx = t.go(Input::OpenFailed { id: id("phone") });
        assert!(!fx.contains(&close("fire")) && fx.contains(&close("phone")), "{fx:?}");
        assert_eq!(t.e.playing(), Some("fire"));
        assert_eq!(t.e.activity(), &Activity::Playing);
    }

    #[test]
    fn unrequested_close_retries_on_schedule_then_goes_idle() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.at(0, Input::Closed { id: id("fire") });
        assert!(!fx.contains(&open("fire")));
        assert_eq!(t.e.activity(), &Activity::Reconnecting { attempt: 1 });
        let mut opens = vec![];
        for s in 1..=120 {
            if t.at(s, Input::Tick).contains(&open("fire")) {
                opens.push(s);
                t.at(s, Input::OpenFailed { id: id("fire") });
            }
        }
        assert_eq!(opens, vec![2, 7, 22, 52]);
        assert_eq!(t.e.activity(), &Activity::Idle);
    }

    #[test]
    fn reconnect_off_goes_idle_immediately() {
        let mut t = T::with(settings_with(|s| s.reconnect = false));
        t.playing_fire();
        let fx = t.go(Input::Closed { id: id("fire") });
        assert!(fx.contains(&listen("fire")) && fx.contains(&listen("phone")), "{fx:?}");
        assert_eq!(t.e.activity(), &Activity::Idle);
        assert!((1..=60).all(|s| !t.at(s, Input::Tick).contains(&open("fire"))));
    }

    #[test]
    fn other_device_opening_cancels_retry() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.at(0, Input::Closed { id: id("fire") });
        assert!(fx.contains(&listen("phone")), "{fx:?}");
        t.at(1, Input::Opened { id: id("phone") });
        assert_eq!(t.e.playing(), Some("phone"));
        assert!((2..=60).all(|s| !t.at(s, Input::Tick).contains(&open("fire"))));
    }

    #[test]
    fn removed_playing_device_clears_without_retry() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.go(Input::DeviceRemoved { id: id("fire") });
        assert!(fx.contains(&listen("phone")), "{fx:?}");
        assert_eq!(t.e.playing(), None);
        assert_eq!(t.e.activity(), &Activity::Idle);
        assert_eq!(t.go(Input::Closed { id: id("fire") }), vec![]);
        assert!((1..=60).all(|s| !t.at(s, Input::Tick).contains(&open("fire"))));
        assert!(t.e.devices().all(|(d, _)| d != "fire"));
    }

    #[test]
    fn radio_off_then_on_restarts() {
        let mut t = T::new();
        t.playing_fire();
        assert_eq!(t.go(Input::Radio { on: false }), vec![]);
        assert!(!t.e.radio_on());
        assert_eq!(t.e.playing(), None);
        assert_eq!(t.go(Input::Closed { id: id("fire") }), vec![]);
        let fx = t.go(Input::Radio { on: true });
        assert!(fx.contains(&open("fire")) && fx.contains(&listen("phone")), "{fx:?}");
    }

    #[test]
    fn failed_open_closes_the_connection() {
        let mut t = T::with(settings_with(|s| s.allow_incoming = false));
        t.go(Input::Startup);
        t.go(Input::Connect { id: id("phone") });
        assert!(t.go(Input::OpenFailed { id: id("phone") }).contains(&close("phone")));
    }

    #[test]
    fn duplicate_opened_is_ignored_even_mid_switch() {
        let mut t = T::new();
        t.playing_fire();
        assert_eq!(t.go(Input::Opened { id: id("fire") }), vec![]);
        t.go(Input::Switch { id: id("phone") });
        assert_eq!(t.go(Input::Opened { id: id("fire") }), vec![]);
        assert_eq!(t.e.activity(), &Activity::Switching { to: id("phone") });
    }

    fn hp() -> Option<OutputChoice> {
        Some(OutputChoice { id: id("hp"), name: id("Headphones") })
    }

    #[test]
    fn opened_applies_saved_output() {
        let mut t = T::with(settings_with(|s| {
            s.devices.entry(id("fire")).or_default().output = hp();
        }));
        t.go(Input::Startup);
        let fx = t.go(Input::Opened { id: id("fire") });
        let out = fx.iter().position(|f| *f == Effect::ApplyOutput { id: id("fire"), output: hp() }).expect("ApplyOutput");
        let vol = fx.iter().position(|f| matches!(f, Effect::ApplyVolume { .. })).expect("ApplyVolume");
        assert!(out < vol, "{fx:?}");
        let mut u = T::new();
        u.go(Input::Startup);
        assert!(u.go(Input::Opened { id: id("phone") }).contains(&Effect::ApplyOutput { id: id("phone"), output: None }));
    }

    #[test]
    fn set_output_applies_only_to_playing() {
        let mut t = T::new();
        t.playing_fire();
        assert_eq!(
            t.go(Input::SetOutput { id: id("fire"), output: hp() }),
            vec![Effect::ApplyOutput { id: id("fire"), output: hp() }, Effect::Save]
        );
        assert_eq!(t.go(Input::SetOutput { id: id("phone"), output: hp() }), vec![Effect::Save]);
        assert_eq!(t.e.settings().devices["phone"].output, hp());
    }

    #[test]
    fn radio_on_while_already_on_does_nothing() {
        let mut t = T::with(settings_with(|s| s.last_device = Some(id("fire"))));
        assert!(t.go(Input::Startup).contains(&open("fire")));
        assert_eq!(t.go(Input::Radio { on: true }), vec![]);
    }

    #[test]
    fn suspend_resume_reopens_last_playing() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.go(Input::Suspend);
        assert!(fx.contains(&close("fire")), "{fx:?}");
        assert_eq!(t.go(Input::Closed { id: id("fire") }), vec![]);
        let fx = t.go(Input::Resume);
        assert!(fx.contains(&open("fire")) && fx.contains(&listen("phone")), "{fx:?}");
        assert_eq!(t.e.activity(), &Activity::Resuming);
        t.go(Input::Opened { id: id("fire") });
        assert_eq!(t.e.activity(), &Activity::Playing);
    }

    #[test]
    fn incoming_off_closes_listeners() {
        let mut t = T::new();
        t.go(Input::Startup);
        let off = Input::SetSwitches { start_with_windows: true, allow_incoming: false, reconnect: true, fix_silence: true };
        let fx = t.go(off);
        for d in ["fire", "phone", "tab"] {
            assert!(fx.contains(&close(d)), "{fx:?}");
        }
        assert!(fx.contains(&Effect::Save) && !fx.iter().any(|f| matches!(f, Effect::SetStartup { .. })));
        let on = Input::SetSwitches { start_with_windows: false, allow_incoming: true, reconnect: true, fix_silence: true };
        let fx = t.go(on);
        assert!(fx.contains(&listen("fire")) && fx.contains(&Effect::SetStartup { enabled: false }), "{fx:?}");
    }

    #[test]
    fn loudness_is_saved_per_device() {
        let mut t = T::new();
        t.go(Input::Startup);
        let fx = t.go(Input::SetLoudness { id: id("fire"), on: true });
        assert!(fx.contains(&Effect::Save), "{fx:?}");
        assert_eq!((t.e.even_loudness("fire"), t.e.even_loudness("phone")), (true, false));
        t.go(Input::SetLoudness { id: id("fire"), on: false });
        assert!(!t.e.even_loudness("fire"));
    }

    #[test]
    fn set_volume_applies_only_to_playing() {
        let mut t = T::new();
        t.playing_fire();
        let fx = t.go(Input::SetVolume { id: id("fire"), volume: 40 });
        assert!(fx.contains(&Effect::ApplyVolume { id: id("fire"), volume: 40 }) && fx.contains(&Effect::Save));
        let fx = t.go(Input::SetVolume { id: id("phone"), volume: 20 });
        assert!(!fx.iter().any(|e| matches!(e, Effect::ApplyVolume { .. })), "{fx:?}");
        assert_eq!(t.e.settings().devices["phone"].volume, 20);
    }

    fn vol(d: &str, volume: u8) -> Effect {
        Effect::ApplyVolume { id: id(d), volume }
    }

    fn muted_fire() -> T {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::SetVolume { id: id("fire"), volume: 70 });
        t.go(Input::ToggleMute);
        t
    }

    #[test]
    fn muting_plays_at_zero_and_keeps_the_saved_volume() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::SetVolume { id: id("fire"), volume: 70 });
        assert_eq!(t.go(Input::ToggleMute), vec![vol("fire", 0)]);
        assert_eq!((t.e.muted(), t.e.volume("fire")), (Some("fire"), 0));
        assert_eq!(t.e.settings().devices["fire"].volume, 70);
        assert_eq!(t.go(Input::ToggleMute), vec![vol("fire", 70)]);
        assert_eq!((t.e.muted(), t.e.volume("fire")), (None, 70));
    }

    #[test]
    fn with_nothing_playing_the_toggle_does_nothing() {
        let mut t = T::new();
        t.go(Input::Startup);
        assert_eq!(t.go(Input::ToggleMute), vec![]);
        assert_eq!(t.e.muted(), None);
    }

    #[test]
    fn moving_the_slider_unmutes() {
        let mut t = muted_fire();
        let fx = t.go(Input::SetVolume { id: id("fire"), volume: 40 });
        assert!(fx.contains(&vol("fire", 40)), "{fx:?}");
        assert_eq!(t.e.muted(), None);
    }

    #[test]
    fn a_mute_survives_a_drop() {
        let mut t = muted_fire();
        t.go(Input::Closed { id: id("fire") });
        let fx = t.at(3, Input::Opened { id: id("fire") });
        assert!(fx.contains(&vol("fire", 0)), "{fx:?}");
    }

    #[test]
    fn a_source_can_be_muted_or_unmuted_while_reconnecting() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Closed { id: id("fire") });
        assert_eq!(t.go(Input::ToggleMute), vec![]);
        assert!(t.go(Input::Opened { id: id("fire") }).contains(&vol("fire", 0)));

        let mut t = muted_fire();
        t.go(Input::Closed { id: id("fire") });
        assert_eq!(t.go(Input::ToggleMute), vec![]);
        assert!(t.go(Input::Opened { id: id("fire") }).contains(&vol("fire", 70)));
    }

    #[test]
    fn a_mute_ends_when_retrying_stops() {
        let mut t = muted_fire();
        t.at(0, Input::Closed { id: id("fire") });
        for s in 1..=120 {
            if t.at(s, Input::Tick).contains(&open("fire")) {
                assert_eq!(t.e.muted(), Some("fire"), "{s}");
                t.at(s, Input::OpenFailed { id: id("fire") });
            }
        }
        assert_eq!(t.e.muted(), None);
    }

    #[test]
    fn with_reconnect_off_a_drop_ends_the_mute() {
        let mut t = T::with(settings_with(|s| s.reconnect = false));
        t.playing_fire();
        t.go(Input::ToggleMute);
        t.go(Input::Closed { id: id("fire") });
        assert_eq!(t.e.muted(), None);
    }

    #[test]
    fn switching_source_ends_the_mute() {
        let mut t = muted_fire();
        t.go(Input::Switch { id: id("phone") });
        let fx = t.go(Input::Opened { id: id("phone") });
        assert!(fx.contains(&vol("phone", 100)), "{fx:?}");
        assert_eq!(t.e.muted(), None);
    }

    #[test]
    fn a_failed_switch_keeps_the_mute() {
        let mut t = muted_fire();
        t.go(Input::Switch { id: id("phone") });
        t.go(Input::OpenFailed { id: id("phone") });
        assert_eq!(t.e.muted(), Some("fire"));
    }

    #[test]
    fn quitting_while_muted_never_turns_the_sound_up() {
        let mut t = muted_fire();
        let fx = t.go(Input::Suspend);
        assert!(!fx.iter().any(|f| matches!(f, Effect::ApplyVolume { .. })), "{fx:?}");
        assert_eq!((t.e.volume("fire"), t.e.settings().devices["fire"].volume), (0, 70));
    }

    #[test]
    fn waking_from_sleep_ends_the_mute() {
        let mut t = muted_fire();
        t.go(Input::Suspend);
        t.go(Input::Resume);
        assert_eq!(t.e.muted(), None);
        assert!(t.go(Input::Opened { id: id("fire") }).contains(&vol("fire", 70)));
    }

    fn disconnected() -> T {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Disconnect);
        t
    }

    fn connects(fx: &[Effect]) -> bool {
        fx.iter().any(|f| matches!(f, Effect::Listen { .. } | Effect::Open { .. }))
    }

    #[test]
    fn disconnect_closes_the_device_and_is_saved() {
        let mut t = muted_fire();
        assert_eq!(t.go(Input::Disconnect), vec![close("fire"), Effect::Save]);
        assert!(t.e.settings().disconnected);
        assert_eq!((t.e.playing(), t.e.muted(), t.e.activity()), (None, None, &Activity::Idle));
        assert_eq!(t.go(Input::Closed { id: id("fire") }), vec![]);
    }

    #[test]
    fn nothing_connects_on_its_own_while_disconnected() {
        let switches = |allow_incoming| Input::SetSwitches { start_with_windows: true, allow_incoming, reconnect: true, fix_silence: true };
        let mut t = disconnected();
        for input in [
            Input::Suspend,
            Input::Resume,
            Input::Radio { on: false },
            Input::Radio { on: true },
            Input::DeviceRemoved { id: id("fire") },
            Input::DeviceAdded { id: id("fire"), name: id("Fire TV Stick 4K") },
            switches(false),
            switches(true),
        ] {
            let fx = t.go(input.clone());
            assert!(!connects(&fx), "{input:?}: {fx:?}");
        }
        assert!((1..=120).all(|s| !connects(&t.at(s, Input::Tick))));

        let mut e = Engine::new(settings_with(|s| (s.last_device, s.disconnected) = (Some(id("fire")), true)));
        assert!(!connects(&e.step(Input::Startup, t.base)));
        assert!(!connects(&e.step(Input::DeviceAdded { id: id("fire"), name: id("TV") }, t.base)));

        let mut restarted = T::with(t.e.settings().clone());
        assert!(!connects(&restarted.go(Input::Startup)));
        assert_eq!(restarted.go(Input::Opened { id: id("fire") }), vec![close("fire")]);
        assert_eq!(restarted.e.playing(), None);
    }

    #[test]
    fn disconnect_cancels_a_switch_that_finishes_late() {
        let mid_switch = || {
            let mut t = T::new();
            t.playing_fire();
            t.go(Input::Switch { id: id("phone") });
            let fx = t.go(Input::Disconnect);
            assert!(fx.contains(&close("fire")) && fx.contains(&close("phone")), "{fx:?}");
            t
        };
        let mut t = mid_switch();
        assert_eq!(t.go(Input::Opened { id: id("phone") }), vec![close("phone")]);
        assert_eq!(t.e.playing(), None);

        let mut t = mid_switch();
        assert_eq!(t.go(Input::OpenFailed { id: id("phone") }), vec![close("phone")]);
        assert_eq!(t.e.activity(), &Activity::Idle);
        assert!((1..=120).all(|s| !connects(&t.at(s, Input::Tick))));
    }

    #[test]
    fn disconnect_forgets_a_device_waiting_to_reopen() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Suspend);
        t.go(Input::Disconnect);
        assert_eq!(t.go(Input::Resume), vec![]);

        let mut e = Engine::new(settings_with(|s| s.last_device = Some(id("fire"))));
        let now = Instant::now();
        e.step(Input::Startup, now);
        e.step(Input::Disconnect, now);
        let fx = e.step(Input::DeviceAdded { id: id("fire"), name: id("TV") }, now);
        assert!(!connects(&fx), "{fx:?}");
    }

    #[test]
    fn connect_ends_the_disconnect_without_letting_others_in_first() {
        let mut t = disconnected();
        assert_eq!(t.go(Input::Connect { id: id("tab") }), vec![Effect::Save, open("tab")]);
        assert!(!t.e.settings().disconnected);
        t.go(Input::Opened { id: id("tab") });
        assert_eq!(t.e.playing(), Some("tab"));
        t.go(Input::Closed { id: id("tab") });
        assert_eq!(t.e.activity(), &Activity::Reconnecting { attempt: 1 });
    }

    #[test]
    fn a_cancelled_switch_cannot_get_in_before_the_clicked_device() {
        for late in [Input::Opened { id: id("phone") }, Input::OpenFailed { id: id("phone") }] {
            let mut t = T::new();
            t.playing_fire();
            t.go(Input::Switch { id: id("phone") });
            t.go(Input::Disconnect);
            t.go(Input::Connect { id: id("tab") });
            assert_eq!(t.go(late), vec![close("phone")]);
            assert_eq!((t.e.playing(), t.e.activity()), (None, &Activity::Idle));
            t.go(Input::Opened { id: id("tab") });
            assert_eq!(t.e.playing(), Some("tab"));
        }
    }

    #[test]
    fn a_cancelled_switch_failing_after_bluetooth_comes_back_does_not_retry() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Switch { id: id("phone") });
        t.go(Input::Disconnect);
        t.go(Input::Radio { on: false });
        t.go(Input::Radio { on: true });
        t.go(Input::OpenFailed { id: id("phone") });
        assert_eq!(t.e.activity(), &Activity::Idle);
        assert!((1..=120).all(|s| !connects(&t.at(s, Input::Tick))));
    }

    #[test]
    fn unpairing_the_device_being_switched_to_ends_the_switch() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Switch { id: id("phone") });
        assert_eq!(t.go(Input::DeviceRemoved { id: id("phone") }), vec![close("phone")]);
        assert_eq!((t.e.playing(), t.e.activity()), (Some("fire"), &Activity::Playing));
    }

    #[test]
    fn unpairing_the_device_being_resumed_ends_the_resume() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Suspend);
        t.go(Input::Resume);
        t.go(Input::DeviceRemoved { id: id("fire") });
        assert_eq!(t.e.activity(), &Activity::Idle);
    }

    #[test]
    fn unpairing_an_abandoned_device_keeps_the_current_switch() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Switch { id: id("phone") });
        t.go(Input::Switch { id: id("tab") });
        t.go(Input::DeviceRemoved { id: id("phone") });
        assert_eq!(t.e.activity(), &Activity::Switching { to: id("tab") });
    }

    #[test]
    fn a_second_connect_cancels_the_first() {
        let mut t = disconnected();
        t.go(Input::Connect { id: id("phone") });
        assert_eq!(t.go(Input::Connect { id: id("tab") }), vec![close("phone"), open("tab")]);
        assert_eq!(t.go(Input::OpenFailed { id: id("phone") }), vec![close("phone")]);
    }

    #[test]
    fn connecting_another_device_stops_reconnecting() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Closed { id: id("fire") });
        t.go(Input::Connect { id: id("tab") });
        assert_eq!(t.e.activity(), &Activity::Idle);
        assert!((1..=120).all(|s| !t.at(s, Input::Tick).contains(&open("fire"))));
    }

    #[test]
    fn connecting_the_dropped_device_keeps_its_mute() {
        let mut t = muted_fire();
        t.go(Input::Closed { id: id("fire") });
        t.go(Input::Connect { id: id("fire") });
        assert!(t.go(Input::Opened { id: id("fire") }).contains(&vol("fire", 0)));
    }

    #[test]
    fn unpairing_a_switch_target_keeps_showing_the_reconnect() {
        let mut t = T::new();
        t.playing_fire();
        t.go(Input::Switch { id: id("phone") });
        t.go(Input::Closed { id: id("fire") });
        t.go(Input::DeviceRemoved { id: id("phone") });
        assert_eq!(t.e.activity(), &Activity::Reconnecting { attempt: 1 });
    }

    #[test]
    fn unpairing_the_clicked_device_lets_the_others_connect() {
        let mut t = disconnected();
        t.go(Input::Connect { id: id("tab") });
        let fx = t.go(Input::DeviceRemoved { id: id("tab") });
        assert!(fx.contains(&listen("fire")) && fx.contains(&listen("phone")), "{fx:?}");
    }

    #[test]
    fn a_failed_connect_still_ends_the_disconnect() {
        let mut t = disconnected();
        t.go(Input::Connect { id: id("tab") });
        let fx = t.go(Input::OpenFailed { id: id("tab") });
        assert!(fx.contains(&listen("fire")) && fx.contains(&listen("phone")), "{fx:?}");
    }

    #[test]
    fn devices_are_sorted_by_name() {
        let mut t = T::new();
        t.go(Input::DeviceAdded { id: id("amp"), name: id("Zune") });
        assert_eq!(t.e.devices().map(|(d, _)| d).collect::<Vec<_>>(), ["fire", "phone", "tab", "amp"]);
    }
}
