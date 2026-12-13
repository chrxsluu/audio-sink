use crate::engine::{Effect, Engine, Input};
use crate::recovery::{Action, KickReason, Sample, Tracker};
use crate::settings::{self, Settings};
use crate::tray::TrayHandle;
use crate::ui::UiCommand;
use crate::view::{self, AudioState, Screen, TrayState};
use crate::win::audio::Audio;
use crate::win::bluetooth::Bluetooth;
use crate::win::{Emit, system};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const METER_INTERVAL: Duration = Duration::from_millis(50);
const HISTORY: usize = crate::dither::HISTORY_COLUMNS;

pub enum Msg {
    Input(Input),
    Ui(UiCommand),
}

#[derive(Clone)]
pub struct Snapshot {
    pub screen: Screen,
    pub settings: Settings,
    pub tray: (TrayState, String),
}

impl Snapshot {
    pub fn new(settings: Settings) -> Snapshot {
        Snapshot { screen: Screen::NoDevices, settings, tray: (TrayState::Idle, "audio-sink".into()) }
    }
}

struct Worker {
    engine: Engine,
    bluetooth: Bluetooth,
    audio: Audio,
    tracker: Tracker,
    sample: Sample,
    volume_applied: bool,
    radio_checked: Instant,
    visible: bool,
    history: VecDeque<f32>,
    manual: bool,
    path: std::path::PathBuf,
    snapshot: Arc<Mutex<Snapshot>>,
    tray: TrayHandle,
    repaint: egui::Context,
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
        let bluetooth = Bluetooth::start(emitter(tx));
        let mut w = Worker {
            engine: Engine::new(settings),
            bluetooth,
            audio,
            tracker: Tracker::default(),
            sample: Sample::default(),
            volume_applied: false,
            radio_checked: Instant::now(),
            visible: false,
            history: VecDeque::new(),
            manual: false,
            path: settings::data_dir().join("settings.json"),
            snapshot,
            tray,
            repaint,
        };
        w.input(Input::Startup);
        let mut next_sample = Instant::now();
        let mut next_meter = Instant::now();
        let (mut wakes, mut window) = (0u32, Instant::now());
        loop {
            let metering = w.visible && w.engine.playing().is_some();
            let due = if metering { next_sample.min(next_meter) } else { next_sample };
            let wait = due.saturating_duration_since(Instant::now()).min(crate::recovery::SAMPLE_INTERVAL);
            match rx.recv_timeout(wait) {
                Ok(Msg::Input(i)) => w.input(i),
                Ok(Msg::Ui(cmd)) => {
                    if w.ui(cmd) {
                        next_sample = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if now >= next_sample {
                w.input(Input::Tick);
                next_sample = Instant::now() + w.sample();
                next_meter = now + METER_INTERVAL;
            } else if metering && now >= next_meter {
                w.meter();
                next_meter = now + METER_INTERVAL;
            }
            w.publish();
            wakes += 1;
            if window.elapsed() >= Duration::from_secs(5) {
                if w.visible {
                    system::log(&format!("engine: {wakes} wakes in 5 s"));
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
        }
    }

    fn apply(&mut self, effect: &Effect) {
        system::log(&format!("out {effect:?}"));
        match effect {
            Effect::Listen { .. } | Effect::Open { .. } | Effect::Close { .. } => self.bluetooth.apply(effect),
            Effect::ApplyOutput { .. } => {}
            Effect::ApplyVolume { id, volume } => {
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
            UiCommand::SetSwitches { start_with_windows, allow_incoming, reconnect, fix_silence } => {
                Input::SetSwitches { start_with_windows, allow_incoming, reconnect, fix_silence }
            }
            UiCommand::RestartAudio => {
                self.manual = true;
                return true;
            }
            UiCommand::OpenBluetoothSettings => {
                system::open_url("ms-settings:bluetooth");
                return false;
            }
            UiCommand::OpenLogFolder => {
                system::open_url(&settings::data_dir().to_string_lossy());
                return false;
            }
            UiCommand::Quit => {
                for effect in self.engine.step(Input::Suspend, Instant::now()) {
                    self.apply(&effect);
                }
                self.follow_playing();
                self.tray.remove();
                std::process::exit(0);
            }
            UiCommand::Close => return false,
            UiCommand::Visible(visible) => {
                self.visible = visible;
                self.history.clear();
                return false;
            }
        };
        self.input(input);
        false
    }

    fn sample(&mut self) -> Duration {
        if !self.engine.radio_on() && self.radio_checked.elapsed() >= Duration::from_secs(10) {
            self.radio_checked = Instant::now();
            self.bluetooth.recheck_radio();
        }
        let fix = self.engine.settings().fix_silence;
        let manual = std::mem::take(&mut self.manual);
        let Some(id) = self.tracker.id().map(str::to_string) else { return crate::recovery::SAMPLE_INTERVAL };
        self.sample = self.audio.sample(&id);
        if self.visible {
            self.push_level(self.sample.peak);
        }
        if !self.volume_applied && self.sample.session_found {
            let volume = self.engine.settings().devices.get(&id).map_or(100, |d| d.volume);
            self.volume_applied = self.audio.set_volume(&id, volume);
        }
        let Some(recovery) = self.tracker.recovery_mut() else { return crate::recovery::SAMPLE_INTERVAL };
        let decision = recovery.step(&self.sample, Instant::now(), manual, fix);
        match decision.action {
            Action::Mute => {
                self.audio.set_mute(&id, true);
            }
            Action::Unmute => {
                self.audio.set_mute(&id, false);
            }
            Action::None => {}
        }
        if decision.event != crate::recovery::Event::None {
            system::log(&format!("audio {:?} {:?}", decision.event, self.sample));
        }
        decision.next_wake
    }

    fn meter(&mut self) {
        if let Some(id) = self.tracker.id().map(str::to_string) {
            let peak = self.audio.peak(&id);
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
            ..AudioState::default()
        });
        let snapshot = Snapshot {
            screen: view::screen(&self.engine, &audio),
            settings: self.engine.settings().clone(),
            tray: view::tray(&self.engine, &audio),
        };
        self.tray.set(snapshot.tray.0, &snapshot.tray.1);
        *self.snapshot.lock().unwrap() = snapshot;
        if self.visible {
            self.repaint.request_repaint();
        }
    }
}
