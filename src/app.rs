use crate::engine::{Effect, Engine, Input};
use crate::recovery::{Action, KickReason, Phase, Sample, Tracker};
use crate::settings::{self, Settings};
use crate::tray::TrayHandle;
use crate::speaker_class::{ClassValues, SPEAKER, is_speaker};
use crate::ui::{SpeakerState, UiCommand};
use crate::view::{self, AudioState, OutputDevice, Screen, Tray, TrayState};
use crate::win::audio::Audio;
use crate::win::bluetooth::Bluetooth;
use crate::win::relay::Relay;
use crate::update::{self, Release, UpdateState};
use crate::win::{Emit, bt_class, system};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELAY_RETRY: Duration = Duration::from_secs(30);
const BIND_INTERVAL: Duration = Duration::from_millis(100);
const METER_INTERVAL: Duration = Duration::from_millis(50);
const HISTORY: usize = crate::dither::HISTORY_COLUMNS;

pub enum Msg {
    Input(Input),
    Ui(UiCommand),
    SpeakerClassDone { on: bool, changed: bool, previous: ClassValues },
    UpdateChecked { manual: bool, result: Result<Release, String> },
    UpdateProgress(u8),
    UpdateDownloaded(Result<Vec<u8>, String>),
}

#[derive(Clone)]
pub struct Snapshot {
    pub screen: Screen,
    pub settings: Settings,
    pub speaker: SpeakerState,
    pub tray: Tray,
    pub hotkey_ok: bool,
    pub update: UpdateState,
}

impl Snapshot {
    pub fn new(settings: Settings) -> Snapshot {
        Snapshot { screen: Screen::NoDevices, settings, speaker: SpeakerState::default(), tray: Tray { state: TrayState::Idle, tip: "audio-sink".into(), mute: None }, hotkey_ok: true, update: UpdateState::Idle }
    }
}

struct Worker {
    tx: Sender<Msg>,
    speaker: SpeakerState,
    engine: Engine,
    bluetooth: Bluetooth,
    audio: Audio,
    tracker: Tracker,
    sample: Sample,
    volume_applied: bool,
    radio_checked: Instant,
    visible: bool,
    history: VecDeque<f32>,
    relay: Option<(String, Relay)>,
    outputs: Vec<OutputDevice>,
    default_output: String,
    default_output_id: String,
    stale_mute_cleared: bool,
    relay_failed: Option<((String, String), Instant)>,
    manual: bool,
    path: std::path::PathBuf,
    snapshot: Arc<Mutex<Snapshot>>,
    tray: TrayHandle,
    repaint: egui::Context,
    update: UpdateState,
    checking: bool,
    manual_waiting: bool,
    next_update: Instant,
}

pub fn emitter(tx: Sender<Msg>) -> Emit {
    let tx = Mutex::new(tx);
    Arc::new(move |input| {
        let _ = tx.lock().unwrap().send(Msg::Input(input));
    })
}

pub fn spawn_engine(
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    settings: Settings,
    snapshot: Arc<Mutex<Snapshot>>,
    tray: TrayHandle,
    repaint: egui::Context,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let audio = Audio::new();
        let bluetooth = Bluetooth::start(emitter(tx.clone()));
        let mut w = Worker {
            tx,
            speaker: SpeakerState { on: is_speaker(bt_class::read()), ..SpeakerState::default() },
            engine: Engine::new(settings),
            bluetooth,
            audio,
            tracker: Tracker::default(),
            sample: Sample::default(),
            volume_applied: false,
            radio_checked: Instant::now(),
            visible: false,
            history: VecDeque::new(),
            relay: None,
            outputs: Vec::new(),
            default_output: String::new(),
            default_output_id: String::new(),
            stale_mute_cleared: false,
            relay_failed: None,
            manual: false,
            path: settings::data_dir().join("settings.json"),
            snapshot,
            tray,
            repaint,
            update: UpdateState::Idle,
            checking: false,
            manual_waiting: false,
            next_update: Instant::now(),
        };
        w.input(Input::Startup);
        let mut next_sample = Instant::now();
        let mut next_meter = Instant::now();
        let mut next_bind = Instant::now();
        let (mut wakes, mut window) = (0u32, Instant::now());
        loop {
            let metering = w.visible && w.engine.playing().is_some();
            let awaiting = w.awaiting_relay();
            let holding = w.engine.muted().is_some_and(|id| w.engine.playing() == Some(id));
            let mut due = if metering { next_sample.min(next_meter) } else { next_sample };
            if awaiting || holding {
                due = due.min(next_bind);
            }
            let wait = due.saturating_duration_since(Instant::now()).min(crate::recovery::SAMPLE_INTERVAL);
            match rx.recv_timeout(wait) {
                Ok(Msg::Input(i)) => w.input(i),
                Ok(Msg::SpeakerClassDone { on, changed, previous }) => w.speaker_class_done(on, changed, previous),
                Ok(Msg::UpdateChecked { manual, result }) => w.update_checked(manual, result),
                Ok(Msg::UpdateProgress(p)) => w.update_progress(p),
                Ok(Msg::UpdateDownloaded(result)) => w.update_downloaded(result),
                Ok(Msg::Ui(cmd)) => {
                    if w.ui(cmd) {
                        next_sample = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if now >= w.next_update && !w.checking {
                w.check_updates(false);
                w.next_update = now + Duration::from_secs(24 * 3600);
            }
            if now >= next_sample {
                w.input(Input::Tick);
                next_sample = Instant::now() + w.sample();
                next_meter = now + METER_INTERVAL;
            } else {
                if metering && now >= next_meter {
                    w.meter();
                    next_meter = now + METER_INTERVAL;
                }
                if (awaiting || holding) && now >= next_bind {
                    if awaiting {
                        w.bind_relay();
                    }
                    if holding {
                        w.hold_mute();
                    }
                    next_bind = now + BIND_INTERVAL;
                }
            }
            w.publish();
            w.log_relay();
            wakes += 1;
            if window.elapsed() >= Duration::from_secs(5) {
                if w.visible {
                    let level = w.history.iter().copied().fold(0.0f32, f32::max);
                    system::log(&format!("engine: {wakes} wakes in 5 s, loudest {:.1} dBFS", 20.0 * level.max(1e-6).log10()));
                }
                (wakes, window) = (0, Instant::now());
            }
        }
    })
}

impl Worker {
    fn input(&mut self, input: Input) {
        if input != Input::Tick {
            system::log(&format!("in  {input:?}"));
        }
        if input == Input::Resume {
            self.bluetooth.recheck_radio();
        }
        for effect in self.engine.step(input, Instant::now()) {
            self.apply(&effect);
        }
        self.follow_playing();
        self.reconcile();
    }

    fn refresh_outputs(&mut self) {
        let (outputs, default_output, default_output_id) = crate::win::outputs::list();
        if outputs != self.outputs {
            self.relay_failed = None;
        }
        (self.outputs, self.default_output, self.default_output_id) = (outputs, default_output, default_output_id);
    }

    fn relaying(&self, id: &str) -> bool {
        self.relay.as_ref().is_some_and(|(d, _)| d == id)
    }

    fn wanted_relay(&self) -> Option<(String, String)> {
        let id = self.engine.playing()?;
        let saved = self.engine.settings().devices.get(id).and_then(|d| d.output.as_ref());
        view::relay_target(saved, &self.outputs, &self.default_output_id, self.engine.even_loudness(id)).map(|render| (id.to_string(), render))
    }

    fn wants_relay(&self, id: &str) -> bool {
        self.wanted_relay().is_some_and(|w| w.0 == id && !self.gave_up_on(&w))
    }

    fn awaiting_relay(&self) -> bool {
        self.relay.is_none()
            && self.engine.playing().is_some_and(|id| self.wants_relay(id))
            && self.tracker.recovery().is_none_or(|r| r.phase() != Phase::KickMuted)
    }

    fn bind_relay(&mut self) {
        if let Some(id) = self.tracker.id().map(str::to_string)
            && self.audio.capture_id(&id).is_none()
        {
            let _ = self.audio.sample(&id);
        }
        self.reconcile();
    }

    fn hold_mute(&mut self) {
        let Some(id) = self.engine.muted().map(str::to_string) else { return };
        if self.relaying(&id) {
            self.audio.set_mute(&id, true);
        } else {
            self.audio.set_volume(&id, 0);
        }
    }

    fn gave_up_on(&self, pair: &(String, String)) -> bool {
        self.relay_failed.as_ref().is_some_and(|(p, _)| p == pair)
    }

    fn give_up(&mut self, pair: (String, String)) {
        self.relay_failed = Some((pair, Instant::now()));
    }

    fn release_to_windows(&mut self, device: &str) {
        let volume = self.engine.volume(device);
        self.volume_applied = self.audio.set_volume(device, volume);
        self.audio.set_mute(device, false);
    }

    fn reconcile(&mut self) {
        if let Some((device, relay)) = &self.relay {
            relay.set_compress(self.engine.even_loudness(device));
        }
        let wanted = self.wanted_relay();
        if self.relay_failed.as_ref().is_some_and(|(pair, _)| Some(pair) != wanted.as_ref()) {
            self.relay_failed = None;
        }
        let retrying = self.relay_failed.as_ref().is_some_and(|(_, at)| at.elapsed() >= RELAY_RETRY);
        let current = self.relay.as_ref().map(|(d, r)| (d.clone(), r.render_id().to_string()));
        if let Some(pair) = current.clone().filter(|_| self.relay.as_ref().is_some_and(|(_, r)| r.failed())) {
            system::log("relay output stopped responding, using Windows default");
            self.give_up(pair);
        }
        let streaming = self.sample.is_streaming == Some(true);
        let broken = self.relay.as_ref().is_some_and(|(_, r)| r.failed() || (r.stalled() && streaming));
        let desired = wanted.filter(|w| retrying || !self.gave_up_on(w));
        let kicking = self.tracker.recovery().is_some_and(|r| r.phase() == Phase::KickMuted);
        if desired == current && !broken {
            return;
        }
        if let Some((device, _)) = self.relay.take() {
            system::log(&format!("relay stopped for {device}"));
            self.volume_applied = false;
            if desired.as_ref().is_none_or(|(d, _)| *d != device) {
                self.release_to_windows(&device);
            }
        }
        if kicking {
            return;
        }
        if let Some((device, render)) = desired {
            let volume = self.engine.volume(&device);
            let Some(capture) = self.audio.capture_id(&device) else { return };
            if !retrying {
                self.audio.set_mute(&device, true);
            }
            match Relay::start(&capture, &render, volume, self.engine.settings().relay, self.engine.settings().compressor, self.engine.even_loudness(&device)) {
                Ok(relay) => {
                    let muted = self.audio.set_mute(&device, true);
                    system::log(&format!("relay started for {device} -> {render} (loopback muted: {muted}): {}", relay.info()));
                    self.relay = Some((device, relay));
                    self.relay_failed = None;
                }
                Err(e) => {
                    system::log(&format!("relay failed for {device}, using Windows default: {e}"));
                    if !retrying {
                        self.release_to_windows(&device);
                    }
                    self.give_up((device, render));
                }
            }
        }
    }

    fn follow_playing(&mut self) {
        let before = self.tracker.id().map(str::to_string);
        if let Some(left) = self.tracker.follow(self.engine.playing()) {
            self.audio.set_mute(&left, false);
        }
        if self.tracker.id().map(str::to_string) != before {
            self.history.clear();
            self.sample = Sample::default();
            self.volume_applied = false;
            self.stale_mute_cleared = false;
        }
    }

    fn apply(&mut self, effect: &Effect) {
        system::log(&format!("out {effect:?}"));
        match effect {
            Effect::Listen { .. } | Effect::Open { .. } | Effect::Close { .. } => self.bluetooth.apply(effect),
            Effect::ApplyOutput { .. } => {
                self.relay_failed = None;
                self.refresh_outputs();
            }
            Effect::ApplyVolume { id, volume } => {
                if self.relaying(id) {
                    if let Some((_, r)) = &self.relay {
                        r.set_volume(*volume);
                    }
                    return;
                }
                let ok = self.audio.set_volume(id, *volume);
                if self.engine.playing() == Some(id.as_str()) {
                    self.volume_applied = ok;
                }
            }
            Effect::Save => {
                if let Err(e) = settings::save(&self.path, self.engine.settings()) {
                    system::log(&format!("save failed: {e}"));
                }
            }
            Effect::SetStartup { enabled } => {
                if let Err(e) = system::set_run_at_startup(*enabled) {
                    system::log(&format!("run key failed: {e}"));
                }
            }
        }
    }

    fn ui(&mut self, cmd: UiCommand) -> bool {
        system::log(&format!("ui  {cmd:?}"));
        let input = match cmd {
            UiCommand::Switch(id) => Input::Switch { id },
            UiCommand::Connect(id) => Input::Connect { id },
            UiCommand::TurnOff(id) => Input::TurnOff { id },
            UiCommand::SetVolume(id, volume) => Input::SetVolume { id, volume },
            UiCommand::ToggleMute => Input::ToggleMute,
            UiCommand::SetOutput(id, output) => Input::SetOutput { id, output },
            UiCommand::SetLoudness(id, on) => Input::SetLoudness { id, on },
            UiCommand::SetSwitches { start_with_windows, allow_incoming, reconnect, fix_silence } => {
                Input::SetSwitches { start_with_windows, allow_incoming, reconnect, fix_silence }
            }
            UiCommand::RestartAudio => {
                self.manual = true;
                self.relay_failed = None;
                return true;
            }
            UiCommand::SetSpeakerClass(_) if self.speaker.pending => return false,
            UiCommand::SetSpeakerClass(on) => {
                self.speaker = SpeakerState { pending: true, ..self.speaker };
                let previous = bt_class::read();
                let target = if on { SPEAKER } else { self.engine.settings().bluetooth_class_backup.unwrap_or_default() };
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let changed = bt_class::request(target);
                    let _ = tx.send(Msg::SpeakerClassDone { on, changed, previous });
                });
                return false;
            }
            UiCommand::OpenBluetoothSettings => {
                system::open_url("ms-settings:bluetooth");
                return false;
            }
            UiCommand::OpenLogFolder => {
                system::open_url(&settings::data_dir().to_string_lossy());
                return false;
            }
            UiCommand::CheckForUpdates => {
                self.check_updates(true);
                return false;
            }
            UiCommand::Update => {
                self.start_update();
                return false;
            }
            UiCommand::Quit => {
                self.shutdown();
                std::process::exit(0);
            }
            UiCommand::Close => return false,
            UiCommand::Visible(visible) => {
                self.visible = visible;
                self.history.clear();
                if visible {
                    self.refresh_outputs();
                    self.speaker.on = is_speaker(bt_class::read());
                }
                return false;
            }
        };
        self.input(input);
        false
    }

    fn shutdown(&mut self) {
        let effects = self.engine.step(Input::Suspend, Instant::now());
        self.reconcile();
        self.follow_playing();
        for effect in effects {
            self.apply(&effect);
        }
        if let Err(e) = settings::save(&self.path, self.engine.settings()) {
            system::log(&format!("save failed: {e}"));
        }
        self.tray.remove();
    }

    fn sample(&mut self) -> Duration {
        if !self.engine.radio_on() && self.radio_checked.elapsed() >= Duration::from_secs(10) {
            self.radio_checked = Instant::now();
            self.bluetooth.recheck_radio();
        }
        let fix = self.engine.settings().fix_silence;
        let manual = std::mem::take(&mut self.manual);
        let Some(id) = self.tracker.id().map(str::to_string) else { return crate::recovery::SAMPLE_INTERVAL };
        self.refresh_outputs();
        self.sample = self.audio.sample(&id);
        if self.audio.take_new_session(&id) {
            self.volume_applied = false;
        }
        let relaying = self.relaying(&id);
        if let Some((_, relay)) = self.relay.as_ref().filter(|_| relaying) {
            self.sample.peak = relay.take_peak();
        }
        if relaying {
            if self.sample.session_found && !self.sample.session_muted {
                self.audio.set_mute(&id, true);
            }
            self.sample.session_muted = false;
        } else if !self.stale_mute_cleared && self.sample.session_found {
            self.stale_mute_cleared = true;
            if self.sample.session_muted {
                self.audio.set_mute(&id, false);
                self.sample.session_muted = false;
            }
        }
        if self.visible {
            self.push_level(self.sample.peak);
        }
        if !relaying && !self.volume_applied && self.sample.session_found {
            let volume = self.engine.volume(&id);
            self.volume_applied = self.audio.set_volume(&id, volume);
        }
        let Some(recovery) = self.tracker.recovery_mut() else { return crate::recovery::SAMPLE_INTERVAL };
        let decision = recovery.step(&self.sample, Instant::now(), manual, fix);
        match decision.action {
            Action::Mute if relaying => {
                self.relay = None;
                self.volume_applied = false;
            }
            Action::Mute => {
                self.audio.set_mute(&id, true);
            }
            Action::Unmute if self.relay.is_none() && self.wants_relay(&id) => {}
            Action::Unmute => {
                self.audio.set_mute(&id, false);
            }
            Action::None => {}
        }
        self.reconcile();
        if decision.event != crate::recovery::Event::None {
            system::log(&format!("audio {:?} {:?}", decision.event, self.sample));
        }
        decision.next_wake
    }

    fn check_updates(&mut self, manual: bool) {
        if manual {
            self.update = UpdateState::Checking;
            self.manual_waiting = true;
        }
        if self.checking {
            return;
        }
        self.checking = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = crate::win::update::fetch_latest(&format!("audio-sink/{}", VERSION))
                .and_then(|body| update::parse_latest(&body).ok_or_else(|| "unexpected reply".to_string()));
            let _ = tx.send(Msg::UpdateChecked { manual, result });
        });
    }

    fn update_checked(&mut self, manual: bool, result: Result<Release, String>) {
        self.checking = false;
        self.update = update::finish(&self.update, self.manual_waiting, VERSION, result.as_ref().ok());
        self.manual_waiting = false;
        if !manual {
            self.next_update = Instant::now() + update::next_check(result.is_ok());
        }
        let outcome = match (&result, &self.update) {
            (Err(reason), _) => format!("failed: {reason}"),
            (_, UpdateState::Available(release)) => format!("v{} available", release.version),
            _ => "up to date".to_string(),
        };
        system::log(&format!("update check ({}): {outcome}", if manual { "manual" } else { "auto" }));
    }

    fn start_update(&mut self) {
        let (UpdateState::Available(release) | UpdateState::InstallFailed(release)) = self.update.clone() else {
            return;
        };
        system::log(&format!("update: downloading v{}", release.version));
        self.update = UpdateState::Installing(release.clone(), 0);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let progress = |p| {
                let _ = tx.send(Msg::UpdateProgress(p));
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::win::update::download(&release, &format!("audio-sink/{}", VERSION), progress)
            }))
            .unwrap_or_else(|_| Err("download thread panicked".into()));
            let _ = tx.send(Msg::UpdateDownloaded(result));
        });
    }

    fn update_progress(&mut self, percent: u8) {
        if let UpdateState::Installing(release, _) = &self.update {
            self.update = UpdateState::Installing(release.clone(), percent);
        }
    }

    fn update_downloaded(&mut self, result: Result<Vec<u8>, String>) {
        let UpdateState::Installing(release, _) = self.update.clone() else {
            return;
        };
        let fail = |w: &mut Worker, reason: &dyn std::fmt::Display| {
            system::log(&format!("update: failed: {reason}"));
            w.update = UpdateState::InstallFailed(release.clone());
        };
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(e) => return fail(self, &e),
        };
        system::log(&format!("update: downloaded v{} ({} bytes, sha256 ok)", release.version, bytes.len()));
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(e) => return fail(self, &e),
        };
        let staged = update::aside(&exe, "new");
        if let Err(e) = std::fs::write(&staged, bytes).and_then(|()| update::swap_in(&exe)) {
            let _ = std::fs::remove_file(&staged);
            return fail(self, &e);
        }
        system::log(&format!("update: installed v{}, restarting", release.version));
        self.shutdown();
        system::release_instance();
        if let Err(e) = system::spawn(&exe, &["--updated"]) {
            match update::swap_back(&exe) {
                Ok(()) => system::log(&format!("update: restart failed: {e}, rolled back")),
                Err(e2) => system::log(&format!("update: restart failed: {e}, rollback failed: {e2}")),
            }
            if let Err(e3) = system::spawn(&exe, &[]) {
                system::log(&format!("update: starting the old version failed: {e3}"));
            }
        }
        std::process::exit(0);
    }

    fn speaker_class_done(&mut self, on: bool, changed: bool, previous: ClassValues) {
        system::log(&format!("bluetooth class {}: {}", if on { "set to speaker" } else { "restored" }, if changed { "done" } else { "not changed" }));
        self.speaker = SpeakerState { pending: false, failed: !changed, ..self.speaker };
        if !changed {
            return;
        }
        let backup = if on { self.engine.settings().bluetooth_class_backup.or(Some(previous)) } else { None };
        for effect in self.engine.step(Input::SetBluetoothClassBackup(backup), Instant::now()) {
            self.apply(&effect);
        }
        self.speaker = SpeakerState { on: is_speaker(bt_class::read()), finishing: true, ..SpeakerState::default() };
        if on {
            system::open_url("ms-settings:bluetooth");
        }
    }

    fn log_relay(&self) {
        if let Some((_, relay)) = &self.relay
            && let Some((text, trouble)) = relay.take_report()
            && (self.visible || trouble)
        {
            system::log(&text);
        }
    }

    fn meter(&mut self) {
        if let Some(id) = self.tracker.id().map(str::to_string) {
            let peak = match &self.relay {
                Some((device, relay)) if *device == id => relay.take_peak(),
                _ => self.audio.peak(&id),
            };
            self.push_level(peak);
        }
    }

    fn push_level(&mut self, peak: f32) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(peak);
    }

    fn publish(&mut self) {
        let audio = self.tracker.recovery().map_or_else(AudioState::default, |r| AudioState {
            peak: self.sample.peak,
            history: self.history.iter().copied().collect(),
            is_streaming: self.sample.is_streaming,
            heard_audio: r.heard_audio(),
            restarting: r.restarting(),
            manual_restart: r.kick_reason() == Some(KickReason::Manual),
            exhausted: r.exhausted(),
            relay_failed: view::relay_down(self.relay_failed.as_ref().map(|(pair, _)| pair), self.wanted_relay().as_ref()),
            outputs: self.outputs.clone(),
            default_output: self.default_output.clone(),
        });
        let snapshot = Snapshot {
            screen: view::screen(&self.engine, &audio),
            settings: self.engine.settings().clone(),
            speaker: self.speaker,
            tray: view::tray(&self.engine, &audio),
            hotkey_ok: self.tray.hotkey_ok(),
            update: self.update.clone(),
        };
        self.tray.set(&snapshot.tray);
        *self.snapshot.lock().unwrap() = snapshot;
        if self.visible {
            self.repaint.request_repaint();
        }
    }
}
