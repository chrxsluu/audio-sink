use audio_sink::settings::Settings;
use audio_sink::ui::{Popup, theme};
use audio_sink::update::{Release, UpdateState};
use audio_sink::view::{Loudness, Row, RowAction, Screen, Status, Tone};
use std::io::Write;

fn row(id: &str, name: &str, off: bool, playing: bool) -> Row {
    Row {
        id: id.into(),
        name: name.into(),
        status: if off { "turned off" } else { "" }.into(),
        action: if playing { RowAction::Switch } else { RowAction::Connect },
    }
}

fn status(text: &str, tone: Tone, chip: bool) -> Status {
    Status { text: text.into(), tone, chip, a11y: text.into() }
}

fn current(st: Status, peak: f32, busy: bool) -> Screen {
    let history = (0..170u32)
        .map(|i| {
            let noise = (i.wrapping_mul(2654435761) >> 16) as f32 / 65535.0;
            let envelope = 0.35 + 0.65 * ((i as f32) / 23.0).sin().abs();
            if (60..80).contains(&i) { 0.0 } else { peak * envelope * (0.3 + 0.7 * noise) }
        })
        .collect();
    Screen::Current {
        id: "fire".into(),
        name: "Living Room TV".into(),
        volume: 70,
        muted: st.text == "muted",
        output: audio_sink::view::output_view(
            None,
            &[
                audio_sink::view::OutputDevice { id: "spk".into(), name: "Speakers (Realtek)".into() },
                audio_sink::view::OutputDevice { id: "hp".into(), name: "Headphones (USB)".into() },
            ],
            "Speakers (Realtek)",
        ),
        loudness: Loudness::Off,
        status: st,
        history,
        restart_busy: busy,
        rows: vec![row("phone", "Phone", false, true), row("tab", "Tablet", true, true)],
    }
}

fn with_loudness(value: Loudness) -> Screen {
    let mut screen = current(status("", Tone::Normal, true), 0.6, false);
    if let Screen::Current { loudness, .. } = &mut screen {
        *loudness = value;
    }
    screen
}

fn states() -> Vec<(&'static str, Screen, bool, UpdateState)> {
    let idle_rows = vec![
        row("fire", "Living Room TV", true, false),
        row("phone", "Phone", false, false),
        row("tab", "Tablet", true, false),
    ];
    vec![
        ("Playing", current(status("", Tone::Normal, true), 0.6, false), false, UpdateState::Idle),
        ("Output open", current(status("", Tone::Normal, true), 0.6, false), false, UpdateState::Idle),
        ("Even out loudness", with_loudness(Loudness::On), false, UpdateState::Idle),
        ("Loudness failing", with_loudness(Loudness::Failing), false, UpdateState::Idle),
        ("Quiet", current(status("quiet", Tone::Normal, true), 0.0, false), false, UpdateState::Idle),
        ("Muted", current(status("muted", Tone::Normal, false), 0.6, false), false, UpdateState::Idle),
        ("Restarting", current(status("SILENT restarting (1/3)", Tone::Progress, false), 0.0, true), false, UpdateState::Idle),
        ("Exhausted", current(status("still silent after 3 restarts", Tone::Problem, false), 0.0, false), false, UpdateState::Idle),
        ("Switching", current(status("switching to Phone", Tone::Progress, false), 0.4, false), false, UpdateState::Idle),
        ("Connected, idle", current(status("connected, idle", Tone::Normal, false), 0.0, false), false, UpdateState::Idle),
        ("Resuming", Screen::Nothing { status: Some(status("resuming", Tone::Progress, false)), rows: idle_rows.clone() }, false, UpdateState::Idle),
        ("Reconnecting", Screen::Nothing { status: Some(status("reconnecting (try 2)", Tone::Progress, false)), rows: idle_rows.clone() }, false, UpdateState::Idle),
        ("Reconnecting, muted", Screen::Nothing { status: Some(status("reconnecting (try 2), muted", Tone::Progress, false)), rows: idle_rows.clone() }, false, UpdateState::Idle),
        ("Device off", Screen::Nothing { status: Some(status("Living Room TV is turned off.", Tone::Normal, false)), rows: idle_rows }, false, UpdateState::Idle),
        ("Bluetooth off", Screen::NoBluetooth, false, UpdateState::Idle),
        ("No devices", Screen::NoDevices, false, UpdateState::Idle),
        ("Settings", Screen::NoDevices, true, UpdateState::Idle),
        ("Hotkey taken", Screen::NoDevices, true, UpdateState::Idle),
        ("Credits open", Screen::NoDevices, true, UpdateState::Idle),
        ("Update available", Screen::NoDevices, true, UpdateState::Available(update_release())),
        ("Updating", Screen::NoDevices, true, UpdateState::Installing(update_release(), 100)),
        ("Update failed", Screen::NoDevices, true, UpdateState::InstallFailed(update_release())),
        ("Checking", Screen::NoDevices, true, UpdateState::Checking),
    ]
}

fn update_release() -> Release {
    Release { version: "10.10.10".into(), sha256: "0".repeat(64), size: 1 }
}

struct Preview {
    popups: Vec<Popup>,
    frame: u32,
    out: Option<String>,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        let settings = Settings::default();
        egui::Frame::new().fill(egui::Color32::from_gray(27)).inner_margin(16).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(16.0, 16.0);
            let all = states();
            let mut popups = self.popups.iter_mut();
            for chunk in all.chunks(8) {
                ui.horizontal_top(|ui| {
                    for (name, screen, _, update) in chunk {
                        let popup = popups.next().unwrap();
                        ui.vertical(|ui| {
                            ui.set_width(theme::WIDTH);
                            ui.label(egui::RichText::new(*name).font(theme::small()).color(theme::MUTE));
                            ui.add_space(4.0);
                            popup.show(ui, screen, &settings, audio_sink::ui::SpeakerState::default(), update, env!("CARGO_PKG_VERSION"), *name != "Hotkey taken");
                        });
                    }
                });
            }
        });
        if self.frame == 8
            && let Some(out) = self.out.clone()
        {
            let ctx2 = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                save_png(&image, &out);
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx2.request_repaint();
            })));
        }
        ctx.request_repaint();
    }
}

fn save_png(image: &egui::ColorImage, out: &str) {
    let [w, h] = image.resolution();
    let raw: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
    let mut ffmpeg = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-i", "-", out])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    ffmpeg.stdin.take().unwrap().write_all(&raw).unwrap();
    ffmpeg.wait().unwrap();
}

fn main() -> eframe::Result {
    let out = std::env::args().nth(1);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("audio-sink preview").with_inner_size([1840.0, 1040.0]),
        ..Default::default()
    };
    eframe::run_native(
        "audio-sink preview",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            cc.egui_ctx.set_zoom_factor(0.6);
            let popups = states()
                .iter()
                .map(|(name, _, settings, _)| {
                    let mut p = Popup::default();
                    if *settings {
                        p.open_settings();
                    }
                    if *name == "Output open" {
                        p.open_output_list();
                    }
                    if *name == "Credits open" {
                        p.open_credits();
                    }
                    p
                })
                .collect();
            Ok(Box::new(Preview { popups, frame: 0, out }))
        }),
    )
}
