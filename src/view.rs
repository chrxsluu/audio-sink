use crate::engine::{Activity, Engine};
use crate::settings::OutputChoice;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub outputs: Vec<OutputDevice>,
    pub default_output: String,
    pub peak: f32,
    pub history: Vec<f32>,
    pub is_streaming: Option<bool>,
    pub heard_audio: bool,
    pub restarting: Option<u8>,
    pub manual_restart: bool,
    pub exhausted: bool,
    pub relay_failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutputRow {
    pub choice: Option<OutputChoice>,
    pub label: String,
    pub selected: bool,
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutputView {
    pub label: String,
    pub choices: Vec<OutputRow>,
}

pub fn effective_output(saved: Option<&OutputChoice>, outputs: &[OutputDevice]) -> Option<String> {
    saved.filter(|c| outputs.iter().any(|o| o.id == c.id)).map(|c| c.id.clone())
}

pub fn relay_target(saved: Option<&OutputChoice>, outputs: &[OutputDevice], default_id: &str, even_loudness: bool) -> Option<String> {
    effective_output(saved, outputs).or_else(|| (even_loudness && !default_id.is_empty()).then(|| default_id.to_string()))
}

pub fn relay_down(failed: Option<&(String, String)>, wanted: Option<&(String, String)>) -> bool {
    failed.is_some() && failed == wanted
}

fn current_output(saved: Option<&OutputChoice>, audio: &AudioState) -> OutputView {
    let mut view = output_view(saved, &audio.outputs, &audio.default_output);
    if let (true, Some(c), Some(_)) = (audio.relay_failed, saved, effective_output(saved, &audio.outputs)) {
        view.label = format!("{} not responding · using {}", c.name, audio.default_output);
    }
    view
}

pub fn output_view(saved: Option<&OutputChoice>, outputs: &[OutputDevice], default_name: &str) -> OutputView {
    let default_label = "Windows default".to_string();
    let present = saved.and_then(|c| outputs.iter().find(|o| o.id == c.id));
    let label = match (saved, present) {
        (None, _) => default_label.clone(),
        (Some(_), Some(o)) => o.name.clone(),
        (Some(c), None) => format!("{} unplugged · using {default_name}", c.name),
    };
    let mut choices = vec![OutputRow { choice: None, label: default_label, selected: saved.is_none(), available: true }];
    choices.extend(outputs.iter().map(|o| OutputRow {
        choice: Some(OutputChoice { id: o.id.clone(), name: o.name.clone() }),
        label: o.name.clone(),
        selected: saved.is_some_and(|c| c.id == o.id),
        available: true,
    }));
    if let (Some(c), None) = (saved, present) {
        choices.push(OutputRow { choice: Some(c.clone()), label: format!("{} (unplugged)", c.name), selected: true, available: false });
    }
    OutputView { label, choices }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loudness {
    Off,
    On,
    Failing,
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
    Muted,
    Progress,
    Problem,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tray {
    pub state: TrayState,
    pub tip: String,
    pub mute: Option<bool>,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub status: String,
    pub action: RowAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    NoBluetooth,
    NoDevices,
    Nothing { status: Option<Status>, rows: Vec<Row> },
    Current {
        id: String,
        name: String,
        volume: u8,
        muted: bool,
        output: OutputView,
        loudness: Loudness,
        status: Status,
        history: Vec<f32>,
        restart_busy: bool,
        rows: Vec<Row>,
    },
}

fn status(text: &str, tone: Tone, chip: bool, a11y: &str) -> Status {
    Status { text: text.into(), tone, chip, a11y: a11y.into() }
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200D | 0xE0020..=0xE007F)
}

pub fn display_name(name: &str) -> String {
    let kept: String = name.chars().filter(|c| !is_emoji(*c)).collect();
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if kept.is_empty() { name.to_string() } else { kept }
}

fn name_of(engine: &Engine, id: &str) -> String {
    engine.devices().find(|(d, _, _)| *d == id).map_or_else(|| id.to_string(), |(_, name, _)| display_name(name))
}

fn rows(engine: &Engine) -> Vec<Row> {
    let playing = engine.playing();
    engine
        .devices()
        .filter(|(id, _, _)| Some(*id) != playing)
        .map(|(id, name, blocked)| Row {
            id: id.into(),
            name: display_name(name),
            status: if blocked { "turned off" } else { "" }.into(),
            action: if playing.is_some() { RowAction::Switch } else { RowAction::Connect },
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
    if engine.muted().is_some() {
        return status("muted", Tone::Normal, false, "Muted");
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
        Activity::Reconnecting { attempt } => {
            let muted = if engine.muted().is_some() { ", muted" } else { "" };
            Some(status(
                &format!("reconnecting (try {attempt}){muted}"),
                Tone::Progress,
                false,
                &format!("Reconnecting, try {attempt}{muted}"),
            ))
        }
        Activity::Resuming => Some(status("resuming", Tone::Progress, false, "Resuming")),
        _ => {
            let last = engine.settings().last_device.as_deref()?;
            let (_, name, blocked) = engine.devices().find(|(d, _, _)| *d == last)?;
            let line = format!("{name} is turned off.");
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
            name: name_of(engine, id),
            volume: engine.settings().devices.get(id).map_or(100, |d| d.volume),
            muted: engine.muted() == Some(id),
            output: current_output(engine.settings().devices.get(id).and_then(|d| d.output.as_ref()), audio),
            loudness: match (engine.even_loudness(id), audio.relay_failed) {
                (false, _) => Loudness::Off,
                (true, false) => Loudness::On,
                (true, true) => Loudness::Failing,
            },
            status: current_status(engine, audio),
            history: audio.history.clone(),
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

pub fn tray(engine: &Engine, audio: &AudioState) -> Tray {
    let (state, tip) = tray_state(engine, audio);
    Tray { state, tip, mute: engine.mute_target().map(|_| engine.muted().is_some()) }
}

fn tray_state(engine: &Engine, audio: &AudioState) -> (TrayState, String) {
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
    let muted = if engine.muted().is_some() && status.a11y != "Muted" { ", muted" } else { "" };
    let tip = format!("audio-sink: {}, {}{muted}", name_of(engine, id), lower_first(&status.a11y));
    let state = match status.tone {
        Tone::Problem => TrayState::Problem,
        Tone::Progress => TrayState::Progress,
        Tone::Normal if engine.muted().is_some() => TrayState::Muted,
        Tone::Normal => TrayState::Playing,
    };
    (state, tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_drop_emoji() {
        assert_eq!(display_name("Chris' iPhone📱"), "Chris' iPhone");
        assert_eq!(display_name("🎧 Buds ❤️"), "Buds");
        assert_eq!(display_name("Christopher’s MacBook Pro"), "Christopher’s MacBook Pro");
        assert_eq!(display_name("📱"), "📱");
    }
    use crate::engine::Input;
    use crate::settings::{OutputChoice, Settings};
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

        assert_eq!(
            status(&second_retry(playing()), &AudioState::default()),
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
            st("Fire TV Stick 4K is turned off.", Tone::Normal, false, "Fire TV Stick 4K is turned off.")
        );

        let mut radio = playing();
        radio.step(Input::Radio { on: false }, Instant::now());
        assert_eq!(screen(&radio, &audible()), Screen::NoBluetooth);

        let mut none = Engine::new(Settings::default());
        none.step(Input::Startup, Instant::now());
        assert_eq!(screen(&none, &AudioState::default()), Screen::NoDevices);

        assert_eq!(screen(&engine(), &AudioState::default()), Screen::Nothing { status: None, rows: rows_idle() });
    }

    fn second_retry(mut e: Engine) -> Engine {
        let t0 = Instant::now();
        e.step(Input::Closed { id: "fire".into() }, t0);
        e.step(Input::Tick, t0 + Duration::from_secs(2));
        e.step(Input::OpenFailed { id: "fire".into() }, t0 + Duration::from_secs(2));
        e
    }

    fn muted() -> Engine {
        let mut e = playing();
        e.step(Input::ToggleMute, Instant::now());
        e
    }

    #[test]
    fn a_muted_source_says_so() {
        let idle = AudioState { is_streaming: Some(false), ..AudioState::default() };
        for audio in [audible(), idle] {
            assert_eq!(status(&muted(), &audio), st("muted", Tone::Normal, false, "Muted"));
        }
        assert!(matches!(screen(&muted(), &audible()), Screen::Current { muted: true, volume: 100, .. }));
        assert!(matches!(screen(&playing(), &audible()), Screen::Current { muted: false, .. }));
    }

    #[test]
    fn trouble_outranks_muted() {
        let restarting = AudioState { is_streaming: Some(true), restarting: Some(2), ..AudioState::default() };
        assert_eq!(status(&muted(), &restarting).text, "SILENT restarting (2/3)");
        let exhausted = AudioState { is_streaming: Some(true), exhausted: true, ..AudioState::default() };
        assert_eq!(status(&muted(), &exhausted).text, "still silent after 3 restarts");
    }

    #[test]
    fn reconnecting_says_it_is_still_muted() {
        assert_eq!(
            status(&second_retry(muted()), &AudioState::default()),
            st("reconnecting (try 2), muted", Tone::Progress, false, "Reconnecting, try 2, muted")
        );
    }

    fn rows_idle() -> Vec<Row> {
        ["fire:Fire TV Stick 4K", "phone:iPhone", "tab:Pixel Tablet"]
            .iter()
            .map(|r| {
                let (id, name) = r.split_once(':').unwrap();
                Row { id: id.into(), name: name.into(), status: "".into(), action: RowAction::Connect }
            })
            .collect()
    }

    fn outputs() -> Vec<OutputDevice> {
        vec![OutputDevice { id: "spk".into(), name: "Speakers".into() }, OutputDevice { id: "hp".into(), name: "Headphones".into() }]
    }

    fn hp_choice() -> OutputChoice {
        OutputChoice { id: "hp".into(), name: "Headphones".into() }
    }

    #[test]
    fn effective_output_falls_back_when_missing() {
        assert_eq!(effective_output(Some(&hp_choice()), &outputs()), Some("hp".to_string()));
        assert_eq!(effective_output(Some(&hp_choice()), &outputs()[..1]), None);
        assert_eq!(effective_output(None, &outputs()), None);
    }

    #[test]
    fn relay_target_on_the_default_needs_the_switch_and_a_default_device() {
        assert_eq!(relay_target(None, &outputs(), "spk", false), None);
        assert_eq!(relay_target(None, &outputs(), "spk", true), Some("spk".to_string()));
        assert_eq!(relay_target(None, &outputs(), "hp2", true), Some("hp2".to_string()));
        assert_eq!(relay_target(None, &outputs(), "", true), None);
    }

    #[test]
    fn relay_target_prefers_the_chosen_output_until_it_is_unplugged() {
        assert_eq!(relay_target(Some(&hp_choice()), &outputs(), "spk", true), Some("hp".to_string()));
        assert_eq!(relay_target(Some(&hp_choice()), &outputs()[..1], "spk", true), Some("spk".to_string()));
    }

    #[test]
    fn output_labels_match_spec() {
        assert_eq!(output_view(None, &outputs(), "Speakers").label, "Windows default");
        assert_eq!(output_view(Some(&hp_choice()), &outputs(), "Speakers").label, "Headphones");
        assert_eq!(output_view(Some(&hp_choice()), &outputs()[..1], "Speakers").label, "Headphones unplugged · using Speakers");
    }

    fn rows(v: &OutputView) -> Vec<(Option<&str>, &str, bool, bool)> {
        v.choices.iter().map(|r| (r.choice.as_ref().map(|c| c.id.as_str()), r.label.as_str(), r.selected, r.available)).collect()
    }

    #[test]
    fn output_choices_start_with_windows_default() {
        let v = output_view(None, &outputs(), "Speakers");
        assert_eq!(
            rows(&v),
            vec![(None, "Windows default", true, true), (Some("spk"), "Speakers", false, true), (Some("hp"), "Headphones", false, true)]
        );
    }

    #[test]
    fn selection_is_by_device_not_by_name() {
        let twins = vec![OutputDevice { id: "a".into(), name: "Speakers".into() }, OutputDevice { id: "b".into(), name: "Speakers".into() }];
        let pick = OutputChoice { id: "b".into(), name: "Speakers".into() };
        let v = output_view(Some(&pick), &twins, "Speakers");
        assert_eq!(v.choices.iter().filter(|r| r.selected).count(), 1);
        assert!(v.choices[2].selected);
    }

    #[test]
    fn unplugged_choice_stays_listed_and_selected() {
        let v = output_view(Some(&hp_choice()), &outputs()[..1], "Speakers");
        assert_eq!(rows(&v).last().copied(), Some((Some("hp"), "Headphones (unplugged)", true, false)));
        assert!(!v.choices[0].selected);
    }

    #[test]
    fn current_screen_carries_the_saved_output() {
        let mut e = playing();
        e.step(Input::SetOutput { id: "fire".into(), output: Some(hp_choice()) }, Instant::now());
        let audio = AudioState { outputs: outputs(), default_output: "Speakers".into(), ..audible() };
        let Screen::Current { output, .. } = screen(&e, &audio) else { panic!() };
        assert_eq!(output.label, "Headphones");
    }

    #[test]
    fn failed_relay_says_where_sound_is_playing() {
        let mut e = playing();
        e.step(Input::SetOutput { id: "fire".into(), output: Some(hp_choice()) }, Instant::now());
        let audio = AudioState { outputs: outputs(), default_output: "Speakers".into(), relay_failed: true, ..audible() };
        let Screen::Current { output, .. } = screen(&e, &audio) else { panic!() };
        assert_eq!(output.label, "Headphones not responding · using Speakers");
    }

    #[test]
    fn an_unplugged_output_is_not_blamed_for_a_failed_default() {
        let mut e = playing();
        e.step(Input::SetOutput { id: "fire".into(), output: Some(hp_choice()) }, Instant::now());
        let audio = AudioState { outputs: outputs()[..1].to_vec(), default_output: "Speakers".into(), relay_failed: true, ..audible() };
        let Screen::Current { output, .. } = screen(&e, &audio) else { panic!() };
        assert_eq!(output.label, "Headphones unplugged · using Speakers");
    }

    #[test]
    fn only_a_failure_of_the_wanted_playback_counts() {
        let pair = |device: &str, output: &str| (device.to_string(), output.to_string());
        let wanted = pair("fire", "spk");
        assert!(relay_down(Some(&wanted), Some(&wanted)));
        assert!(!relay_down(Some(&pair("fire", "hp")), Some(&wanted)));
        assert!(!relay_down(Some(&pair("phone", "spk")), Some(&wanted)));
        assert!(!relay_down(None, None));
    }

    #[test]
    fn loudness_says_when_it_is_not_working() {
        let loudness = |e: &Engine, relay_failed| match screen(e, &AudioState { relay_failed, ..audible() }) {
            Screen::Current { loudness, .. } => loudness,
            other => panic!("{other:?}"),
        };
        let mut e = playing();
        e.step(Input::SetLoudness { id: "phone".into(), on: true }, Instant::now());
        assert_eq!((loudness(&e, false), loudness(&e, true)), (Loudness::Off, Loudness::Off));
        e.step(Input::SetLoudness { id: "fire".into(), on: true }, Instant::now());
        assert_eq!((loudness(&e, false), loudness(&e, true)), (Loudness::On, Loudness::Failing));

        e.step(Input::SetLoudness { id: "phone".into(), on: false }, Instant::now());
        e.step(Input::Switch { id: "phone".into() }, Instant::now());
        e.step(Input::Opened { id: "phone".into() }, Instant::now());
        assert_eq!((e.playing(), loudness(&e, false)), (Some("phone"), Loudness::Off), "a switch uses the new device's own setting");
    }

    #[test]
    fn rows_sorted_and_actions_follow_state() {
        let mut e = playing();
        e.step(Input::TurnOff { id: "tab".into() }, Instant::now());
        let Screen::Current { rows, name, volume, .. } = screen(&e, &audible()) else { panic!() };
        assert_eq!((name.as_str(), volume), ("Fire TV Stick 4K", 100));
        let got: Vec<_> = rows.iter().map(|r| (r.id.as_str(), r.status.as_str(), r.action)).collect();
        assert_eq!(got, vec![("phone", "", RowAction::Switch), ("tab", "turned off", RowAction::Switch)]);
    }

    #[test]
    fn restart_button_busy_during_any_restart() {
        let e = playing();
        let busy = |a: AudioState| matches!(screen(&e, &a), Screen::Current { restart_busy: true, .. });
        assert!(!busy(audible()));
        assert!(busy(AudioState { restarting: Some(1), ..audible() }));
        assert!(busy(AudioState { manual_restart: true, ..audible() }));
    }

    fn state_and_tip(e: &Engine, a: &AudioState) -> (TrayState, String) {
        let t = tray(e, a);
        (t.state, t.tip)
    }

    #[test]
    fn the_tray_shows_the_mute() {
        let t = tray(&muted(), &audible());
        assert_eq!((t.state, t.tip.as_str(), t.mute), (TrayState::Muted, "audio-sink: Fire TV Stick 4K, muted", Some(true)));
        assert_eq!(tray(&playing(), &audible()).mute, Some(false));
        assert_eq!(tray(&second_retry(muted()), &AudioState::default()).mute, Some(true));
        assert_eq!(tray(&engine(), &AudioState::default()).mute, None);
        let exhausted = AudioState { exhausted: true, is_streaming: Some(true), ..AudioState::default() };
        let t = tray(&muted(), &exhausted);
        assert_eq!((t.state, t.tip.as_str()), (TrayState::Problem, "audio-sink: Fire TV Stick 4K, still silent after 3 restarts, muted"));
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
        assert_eq!(state_and_tip(&gone, &AudioState::default()), (TrayState::Idle, "audio-sink: nothing playing".into()));
        assert_eq!(state_and_tip(&playing(), &audible()), (TrayState::Playing, "audio-sink: Fire TV Stick 4K, playing".into()));
        let exhausted = AudioState { exhausted: true, is_streaming: Some(true), ..AudioState::default() };
        assert_eq!(
            state_and_tip(&playing(), &exhausted),
            (TrayState::Problem, "audio-sink: Fire TV Stick 4K, still silent after 3 restarts".into())
        );
        let mut rc = playing();
        rc.step(Input::Closed { id: "fire".into() }, t0);
        assert_eq!(state_and_tip(&rc, &AudioState::default()), (TrayState::Progress, "audio-sink: reconnecting, try 1".into()));
        let mut off = playing();
        off.step(Input::TurnOff { id: "fire".into() }, t0);
        assert_eq!(state_and_tip(&off, &AudioState::default()).1, "audio-sink: Fire TV Stick 4K is turned off.");
        let restarting = AudioState { restarting: Some(1), ..audible() };
        assert_eq!(state_and_tip(&playing(), &restarting).0, TrayState::Progress);
        let mut radio = playing();
        radio.step(Input::Radio { on: false }, t0);
        assert_eq!(state_and_tip(&radio, &audible()), (TrayState::Problem, "audio-sink: Bluetooth is off".into()));
    }
}
