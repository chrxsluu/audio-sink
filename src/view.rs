use crate::engine::{Activity, Engine};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub peak: f32,
    pub is_streaming: Option<bool>,
    pub heard_audio: bool,
    pub restarting: Option<u8>,
    pub manual_restart: bool,
    pub exhausted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Progress,
    Problem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Playing,
    Progress,
    Problem,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub text: String,
    pub tone: Tone,
    pub chip: bool,
    pub a11y: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Switch,
    Connect,
    TurnOn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub status: String,
    pub tone: Tone,
    pub action: RowAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    NoBluetooth,
    NoDevices,
    Nothing { status: Option<Status>, rows: Vec<Row> },
    Current { id: String, name: String, volume: u8, status: Status, peak: f32, restart_busy: bool, rows: Vec<Row> },
}

fn status(text: &str, tone: Tone, chip: bool, a11y: &str) -> Status {
    Status { text: text.into(), tone, chip, a11y: a11y.into() }
}

fn name_of<'a>(engine: &'a Engine, id: &'a str) -> &'a str {
    engine.devices().find(|(d, _, _)| *d == id).map_or(id, |(_, name, _)| name)
}

fn rows(engine: &Engine) -> Vec<Row> {
    let playing = engine.playing();
    engine
        .devices()
        .filter(|(id, _, _)| Some(*id) != playing)
        .map(|(id, name, blocked)| Row {
            id: id.into(),
            name: name.into(),
            status: if blocked { "off" } else { "ready" }.into(),
            tone: if blocked { Tone::Problem } else { Tone::Normal },
            action: if blocked {
                RowAction::TurnOn
            } else if playing.is_some() {
                RowAction::Switch
            } else {
                RowAction::Connect
            },
        })
        .collect()
}

fn current_status(engine: &Engine, audio: &AudioState) -> Status {
    if let Activity::Switching { to } = engine.activity() {
        let name = name_of(engine, to);
        return status(&format!("switching to {name}"), Tone::Progress, false, &format!("Switching to {name}"));
    }
    if audio.exhausted {
        return status("still silent after 3 restarts", Tone::Problem, false, "Still silent after 3 restarts");
    }
    if let Some(n) = audio.restarting {
        return status(
            &format!("SILENT restarting ({n}/3)"),
            Tone::Progress,
            false,
            &format!("Silent, restarting audio, attempt {n} of 3"),
        );
    }
    let audible = audio.peak > crate::recovery::SILENCE_PEAK;
    match (audible, audio.is_streaming, audio.heard_audio) {
        (true, _, _) | (false, Some(true), false) => status("", Tone::Normal, true, "Playing"),
        (false, Some(true), true) => status("quiet", Tone::Normal, true, "Playing, quiet"),
        _ => status("connected, idle", Tone::Normal, false, "Connected, idle"),
    }
}

fn nothing_status(engine: &Engine) -> Option<Status> {
    match engine.activity() {
        Activity::Reconnecting { attempt } => Some(status(
            &format!("reconnecting (try {attempt})"),
            Tone::Progress,
            false,
            &format!("Reconnecting, try {attempt}"),
        )),
        Activity::Resuming => Some(status("resuming", Tone::Progress, false, "Resuming")),
        _ => {
            let last = engine.settings().last_device.as_deref()?;
            let (_, name, blocked) = engine.devices().find(|(d, _, _)| *d == last)?;
            let line = format!("{name} is off here.");
            blocked.then(|| status(&line, Tone::Normal, false, &line))
        }
    }
}

pub fn screen(engine: &Engine, audio: &AudioState) -> Screen {
    if !engine.radio_on() {
        return Screen::NoBluetooth;
    }
    if engine.devices().next().is_none() {
        return Screen::NoDevices;
    }
    match engine.playing() {
        Some(id) => Screen::Current {
            id: id.into(),
            name: name_of(engine, id).into(),
            volume: engine.settings().devices.get(id).map_or(100, |d| d.volume),
            status: current_status(engine, audio),
            peak: audio.peak,
            restart_busy: audio.restarting.is_some() || audio.manual_restart,
            rows: rows(engine),
        },
        None => Screen::Nothing { status: nothing_status(engine), rows: rows(engine) },
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

pub fn tray(engine: &Engine, audio: &AudioState) -> (TrayState, String) {
    if !engine.radio_on() {
        return (TrayState::Problem, "audio-sink: Bluetooth is off".into());
    }
    let Some(id) = engine.playing() else {
        let busy = matches!(engine.activity(), Activity::Reconnecting { .. } | Activity::Resuming);
        let state = if busy { TrayState::Progress } else { TrayState::Idle };
        let tip = match nothing_status(engine) {
            Some(s) if s.tone == Tone::Normal => s.a11y,
            Some(s) => lower_first(&s.a11y),
            None => "nothing playing".into(),
        };
        return (state, format!("audio-sink: {tip}"));
    };
    let status = current_status(engine, audio);
    let tip = format!("audio-sink: {}, {}", name_of(engine, id), lower_first(&status.a11y));
    let state = match status.tone {
        Tone::Problem => TrayState::Problem,
        Tone::Progress => TrayState::Progress,
        Tone::Normal => TrayState::Playing,
    };
    (state, tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Input;
    use crate::settings::Settings;
    use std::time::{Duration, Instant};

    fn engine() -> Engine {
        let mut e = Engine::new(Settings::default());
        let now = Instant::now();
        for (i, n) in [("fire", "Fire TV Stick 4K"), ("phone", "iPhone"), ("tab", "Pixel Tablet")] {
            e.step(Input::DeviceAdded { id: i.into(), name: n.into() }, now);
        }
        e.step(Input::Startup, now);
        e
    }

    fn playing() -> Engine {
        let mut e = engine();
        e.step(Input::Opened { id: "fire".into() }, Instant::now());
        e
    }

    fn audible() -> AudioState {
        AudioState { peak: 0.2, is_streaming: Some(true), heard_audio: true, ..AudioState::default() }
    }

    fn status(e: &Engine, a: &AudioState) -> Status {
        match screen(e, a) {
            Screen::Current { status, .. } => status,
            Screen::Nothing { status: Some(status), .. } => status,
            other => panic!("no status on {other:?}"),
        }
    }

    fn st(text: &str, tone: Tone, chip: bool, a11y: &str) -> Status {
        Status { text: text.into(), tone, chip, a11y: a11y.into() }
    }

    #[test]
    fn copy_table_matches_spec() {
        let e = playing();
        assert_eq!(status(&e, &audible()), st("", Tone::Normal, true, "Playing"));
        let quiet = AudioState { peak: 0.0, ..audible() };
        assert_eq!(status(&e, &quiet), st("quiet", Tone::Normal, true, "Playing, quiet"));
        let idle = AudioState { is_streaming: Some(false), ..AudioState::default() };
        assert_eq!(status(&e, &idle), st("connected, idle", Tone::Normal, false, "Connected, idle"));
        let restarting = AudioState { is_streaming: Some(true), restarting: Some(2), ..AudioState::default() };
        assert_eq!(
            status(&e, &restarting),
            st("SILENT restarting (2/3)", Tone::Progress, false, "Silent, restarting audio, attempt 2 of 3")
        );
        let exhausted = AudioState { is_streaming: Some(true), exhausted: true, ..AudioState::default() };
        assert_eq!(
            status(&e, &exhausted),
            st("still silent after 3 restarts", Tone::Problem, false, "Still silent after 3 restarts")
        );

        let mut sw = playing();
        sw.step(Input::Switch { id: "phone".into() }, Instant::now());
        assert_eq!(status(&sw, &audible()), st("switching to iPhone", Tone::Progress, false, "Switching to iPhone"));

        let mut rc = playing();
        let t0 = Instant::now();
        rc.step(Input::Closed { id: "fire".into() }, t0);
        rc.step(Input::Tick, t0 + Duration::from_secs(2));
        rc.step(Input::OpenFailed { id: "fire".into() }, t0 + Duration::from_secs(2));
        assert_eq!(
            status(&rc, &AudioState::default()),
            st("reconnecting (try 2)", Tone::Progress, false, "Reconnecting, try 2")
        );

        let mut rs = playing();
        rs.step(Input::Suspend, Instant::now());
        rs.step(Input::Resume, Instant::now());
        assert_eq!(status(&rs, &AudioState::default()), st("resuming", Tone::Progress, false, "Resuming"));

        let mut off = playing();
        off.step(Input::TurnOff { id: "fire".into() }, Instant::now());
        assert_eq!(
            status(&off, &AudioState::default()),
            st("Fire TV Stick 4K is off here.", Tone::Normal, false, "Fire TV Stick 4K is off here.")
        );

        let mut radio = playing();
        radio.step(Input::Radio { on: false }, Instant::now());
        assert_eq!(screen(&radio, &audible()), Screen::NoBluetooth);

        let mut none = Engine::new(Settings::default());
        none.step(Input::Startup, Instant::now());
        assert_eq!(screen(&none, &AudioState::default()), Screen::NoDevices);

        assert_eq!(screen(&engine(), &AudioState::default()), Screen::Nothing { status: None, rows: rows_idle() });
    }

    fn rows_idle() -> Vec<Row> {
        ["fire:Fire TV Stick 4K", "phone:iPhone", "tab:Pixel Tablet"]
            .iter()
            .map(|r| {
                let (id, name) = r.split_once(':').unwrap();
                Row { id: id.into(), name: name.into(), status: "ready".into(), tone: Tone::Normal, action: RowAction::Connect }
            })
            .collect()
    }

    #[test]
    fn rows_sorted_and_actions_follow_state() {
        let mut e = playing();
        e.step(Input::TurnOff { id: "tab".into() }, Instant::now());
        let Screen::Current { rows, name, volume, .. } = screen(&e, &audible()) else { panic!() };
        assert_eq!((name.as_str(), volume), ("Fire TV Stick 4K", 100));
        let got: Vec<_> = rows.iter().map(|r| (r.id.as_str(), r.status.as_str(), r.tone, r.action)).collect();
        assert_eq!(got, vec![("phone", "ready", Tone::Normal, RowAction::Switch), ("tab", "off", Tone::Problem, RowAction::TurnOn)]);
    }

    #[test]
    fn restart_button_busy_during_any_restart() {
        let e = playing();
        let busy = |a: AudioState| matches!(screen(&e, &a), Screen::Current { restart_busy: true, .. });
        assert!(!busy(audible()));
        assert!(busy(AudioState { restarting: Some(1), ..audible() }));
        assert!(busy(AudioState { manual_restart: true, ..audible() }));
    }

    #[test]
    fn tray_red_only_for_real_problems() {
        let t0 = Instant::now();
        let mut gone = playing();
        gone.step(Input::Closed { id: "fire".into() }, t0);
        for s in 1..=120 {
            let at = t0 + Duration::from_secs(s);
            if gone.step(Input::Tick, at).iter().any(|f| matches!(f, crate::engine::Effect::Open { .. })) {
                gone.step(Input::OpenFailed { id: "fire".into() }, at);
            }
        }
        assert_eq!(tray(&gone, &AudioState::default()), (TrayState::Idle, "audio-sink: nothing playing".into()));
        assert_eq!(tray(&playing(), &audible()), (TrayState::Playing, "audio-sink: Fire TV Stick 4K, playing".into()));
        let exhausted = AudioState { exhausted: true, is_streaming: Some(true), ..AudioState::default() };
        assert_eq!(
            tray(&playing(), &exhausted),
            (TrayState::Problem, "audio-sink: Fire TV Stick 4K, still silent after 3 restarts".into())
        );
        let mut rc = playing();
        rc.step(Input::Closed { id: "fire".into() }, t0);
        assert_eq!(tray(&rc, &AudioState::default()), (TrayState::Progress, "audio-sink: reconnecting, try 1".into()));
        let mut off = playing();
        off.step(Input::TurnOff { id: "fire".into() }, t0);
        assert_eq!(tray(&off, &AudioState::default()).1, "audio-sink: Fire TV Stick 4K is off here.");
        let restarting = AudioState { restarting: Some(1), ..audible() };
        assert_eq!(tray(&playing(), &restarting).0, TrayState::Progress);
        let mut radio = playing();
        radio.step(Input::Radio { on: false }, t0);
        assert_eq!(tray(&radio, &audible()), (TrayState::Problem, "audio-sink: Bluetooth is off".into()));
    }
}
