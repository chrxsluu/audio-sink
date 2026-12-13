#![cfg_attr(windows, windows_subsystem = "windows")]

mod audio_id;
mod dither;
mod engine;
mod recovery;
mod settings;
mod view;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("audio-sink")
            .with_inner_size([340.0, 200.0])
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_ui_native("audio-sink", options, |_ui, _frame| {})
}

#[cfg(not(windows))]
fn main() {
    println!("audio-sink runs on Windows");
}
