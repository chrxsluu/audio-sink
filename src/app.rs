use crate::engine::{Effect, Engine, Input};
use crate::recovery::{Action, KickReason, Recovery, Sample};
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
use std::time::{Duration, Instant};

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

struct Watch {
    id: String,
    recovery: Recovery,
    sample: Sample,
    volume_applied: bool,
}

struct Worker {
    engine: Engine,
    bluetooth: Bluetooth,
    audio: Audio,
    watch: Option<Watch>,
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
            watch: None,
            manual: false,
            path: settings::data_dir().join("settings.json"),
            snapshot,
            tray,
            repaint,
        };
        w.input(Input::Startup);
        let mut next_sample = Instant::now();
        loop {
            let wait = next_sample.saturating_duration_since(Instant::now()).min(crate::recovery::SAMPLE_INTERVAL);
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
            if Instant::now() >= next_sample {
                w.input(Input::Tick);
                next_sample = Instant::now() + w.sample();
            }
            w.publish();
        }
    })
}

impl Worker {
    fn input(&mut self, input: Input) {
        system::log(&format!("in  {input:?}"));
        if let Input::Opened { id } = &input
            && self.watch.as_ref().is_none_or(|w| &w.id != id)
        {
            self.watch = Some(Watch { id: id.clone(), recovery: Recovery::new(), sample: Sample::default(), volume_applied: false });
        }
        for effect in self.engine.step(input, Instant::now()) {
            self.apply(&effect);
        }
        if self.watch.as_ref().is_some_and(|w| Some(w.id.as_str()) != self.engine.playing()) {
            self.watch = None;
        }
    }

    fn apply(&mut self, effect: &Effect) {
        system::log(&format!("out {effect:?}"));
        match effect {
            Effect::Listen { .. } | Effect::Open { .. } | Effect::Close { .. } => self.bluetooth.apply(effect),
            Effect::ApplyVolume { id, volume } => {
                let ok = self.audio.set_volume(id, *volume);
                if let Some(w) = self.watch.as_mut().filter(|w| &w.id == id) {
                    w.volume_applied = ok;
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
            UiCommand::TurnOn(id) => Input::TurnOn { id },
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
                self.tray.remove();
                std::process::exit(0);
            }
            UiCommand::Close => return false,
        };
        self.input(input);
        false
    }

    fn sample(&mut self) -> Duration {
        let fix = self.engine.settings().fix_silence;
        let manual = std::mem::take(&mut self.manual);
        let Some(w) = self.watch.as_mut() else { return crate::recovery::SAMPLE_INTERVAL };
        w.sample = self.audio.sample(&w.id);
        if !w.volume_applied && w.sample.session_found {
            let volume = self.engine.settings().devices.get(&w.id).map_or(100, |d| d.volume);
            w.volume_applied = self.audio.set_volume(&w.id, volume);
        }
        let decision = w.recovery.step(&w.sample, Instant::now(), manual, fix);
        match decision.action {
            Action::Mute => {
                self.audio.set_mute(&w.id, true);
            }
            Action::Unmute => {
                self.audio.set_mute(&w.id, false);
            }
            Action::None => {}
        }
        if decision.event != crate::recovery::Event::None {
            system::log(&format!("audio {:?} {:?}", decision.event, w.sample));
        }
        decision.next_wake
    }

    fn publish(&mut self) {
        let audio = self.watch.as_ref().map_or_else(AudioState::default, |w| {
            let reason = w.recovery.kick_reason();
            AudioState {
                peak: w.sample.peak,
                is_streaming: w.sample.is_streaming,
                heard_audio: w.recovery.heard_audio(),
                restarting: (reason == Some(KickReason::Silence)).then(|| w.recovery.kicks()),
                manual_restart: reason == Some(KickReason::Manual),
                exhausted: w.recovery.exhausted(),
            }
        });
        let snapshot = Snapshot {
            screen: view::screen(&self.engine, &audio),
            settings: self.engine.settings().clone(),
            tray: view::tray(&self.engine, &audio),
        };
        self.tray.set(snapshot.tray.0, &snapshot.tray.1);
        *self.snapshot.lock().unwrap() = snapshot;
        self.repaint.request_repaint();
    }
}
