#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_main {
    use audio_sink::app::{self, Msg, Snapshot};
    use audio_sink::settings;
    use audio_sink::tray::{self, TrayEvent};
    use audio_sink::ui::{Popup, UiCommand, theme};
    use audio_sink::win::{popup, system};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    enum Show {
        Main,
        Settings,
    }

    struct App {
        popup: Popup,
        snapshot: Arc<Mutex<Snapshot>>,
        tx: Sender<Msg>,
        shows: Receiver<Show>,
        hwnd: isize,
        focused_once: bool,
        visible: bool,
        shown_at: std::time::Instant,
        started: std::time::Instant,
        frames: u32,
        resizes: u32,
        window_start: std::time::Instant,
    }

    impl App {
        fn hide(&mut self) {
            self.focused_once = false;
            self.visible = false;
            popup::hide(self.hwnd);
            let _ = self.tx.send(Msg::Ui(UiCommand::Visible(false)));
        }

        fn count_frame(&mut self, resized: bool) {
            self.frames += 1;
            self.resizes += u32::from(resized);
            if self.window_start.elapsed() >= std::time::Duration::from_secs(5) {
                system::log(&format!("popup: {} frames, {} resizes in 5 s", self.frames, self.resizes));
                (self.frames, self.resizes, self.window_start) = (0, 0, std::time::Instant::now());
            }
        }
    }

    impl eframe::App for App {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            while let Ok(show) = self.shows.try_recv() {
                self.focused_once = false;
                self.visible = true;
                self.shown_at = std::time::Instant::now();
                let _ = self.tx.send(Msg::Ui(UiCommand::Visible(true)));
                match show {
                    Show::Main => self.popup.reset(),
                    Show::Settings => self.popup.open_settings(),
                }
            }
            let ctx = ui.ctx().clone();
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide();
            }
            let snapshot = self.snapshot.lock().unwrap().clone();
            let response = ui.scope(|ui| self.popup.show(ui, &snapshot.screen, &snapshot.settings, snapshot.speaker, &snapshot.update, VERSION, snapshot.hotkey_ok));
            let mut hide = false;
            for cmd in response.inner {
                match cmd {
                    UiCommand::Close => hide = true,
                    other => {
                        hide |= matches!(other, UiCommand::OpenBluetoothSettings | UiCommand::OpenLogFolder);
                        let _ = self.tx.send(Msg::Ui(other));
                    }
                }
            }
            let ppp = ui.ctx().pixels_per_point();
            let resized = popup::fit(self.hwnd, (response.response.rect.height() * ppp).ceil() as i32);
            self.count_frame(resized);
            match ui.ctx().input(|i| i.viewport().focused) {
                Some(true) => self.focused_once = true,
                Some(false) if self.focused_once && self.shown_at.elapsed() > std::time::Duration::from_millis(100) => {
                    if tray::left_press_on_icon() {
                        popup::note_closed_by_icon();
                    }
                    hide = true
                }
                _ if self.visible && !self.focused_once && self.shown_at.elapsed() > std::time::Duration::from_secs(5) => {
                    hide = true
                }
                _ => {}
            }
            if hide || popup::shown_unasked(self.hwnd) || (self.visible && !popup::is_visible(self.hwnd)) {
                self.hide();
            }
            if !self.visible && self.started.elapsed() < std::time::Duration::from_secs(3) {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
            if self.visible {
                // With G-Sync/FreeSync for windowed apps, the focused window's frame rate sets the monitor's refresh
                // rate, and with it the cursor's. A popup that redraws rarely drags the whole desktop down to a few Hz.
                ui.ctx().request_repaint();
            }
        }

        fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
            [0.0, 0.0, 0.0, 1.0]
        }
    }

    fn clear_update_leftovers() {
        let Ok(exe) = std::env::current_exe() else { return };
        let had_leftovers = ["old", "new"].iter().any(|s| audio_sink::update::aside(&exe, s).exists());
        std::thread::spawn(move || {
            for _ in 0..20 {
                if audio_sink::update::remove_leftovers(&exe) {
                    if had_leftovers {
                        system::log("removed leftover exe after update");
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        });
    }

    pub fn main() -> eframe::Result {
        let args: Vec<String> = std::env::args_os().skip(1).filter_map(|a| a.into_string().ok()).collect();
        if let Some(target) = audio_sink::speaker_class::parse_helper_args(&args) {
            std::process::exit(if audio_sink::win::bt_class::write(target) { 0 } else { 1 });
        }
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            system::log(&format!("panic: {info}"));
            default_hook(info);
        }));
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let how = if args.iter().any(|a| a == "--updated") {
            "after update"
        } else if args.iter().any(|a| a == "--startup") {
            "at sign-in"
        } else {
            "by hand"
        };
        system::log(&format!("launch v{VERSION} {how}: {exe}"));
        let Some(instance) = system::single_instance() else {
            system::log("already running, showing the popup of the running copy");
            return Ok(());
        };
        clear_update_leftovers();
        let settings = settings::load(&settings::data_dir().join("settings.json"));
        match system::set_run_at_startup(settings.start_with_windows) {
            Ok(()) => system::log(&format!("start with Windows: {}", if settings.start_with_windows { "on" } else { "off" })),
            Err(e) => system::log(&format!("start with Windows could not be set: {e}")),
        }
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("audio-sink")
                .with_icon(egui::IconData { rgba: audio_sink::icon::app_rgba(64), width: 64, height: 64 })
                .with_inner_size([theme::WIDTH, 420.0])
                .with_decorations(false)
                .with_resizable(false)
                .with_always_on_top()
                .with_taskbar(false)
                .with_visible(false),
            ..Default::default()
        };
        let result = eframe::run_native(
            "audio-sink",
            options,
            Box::new(move |cc| {
                theme::apply(&cc.egui_ctx);
                let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                    _ => 0,
                };
                let (tx, rx) = channel();
                let (show_tx, shows) = channel();
                let snapshot = Arc::new(Mutex::new(Snapshot::new(settings.clone())));
                let ctx = cc.egui_ctx.clone();
                let tray_tx = Mutex::new(tx.clone());
                let tray_show = Mutex::new(show_tx.clone());
                let tray = tray::spawn(move |event| {
                    let show = |kind, anchor| {
                        popup::show_at(hwnd, anchor);
                        let _ = tray_show.lock().unwrap().send(kind);
                        ctx.request_repaint();
                    };
                    match event {
                        TrayEvent::Click(x, y) => {
                            if !popup::closed_by_icon_click() {
                                show(Show::Main, Some((x, y)));
                            }
                        }
                        TrayEvent::Open(x, y) => show(Show::Main, Some((x, y))),
                        TrayEvent::Settings(x, y) => show(Show::Settings, Some((x, y))),
                        TrayEvent::ToggleMute => {
                            let _ = tray_tx.lock().unwrap().send(Msg::Ui(UiCommand::ToggleMute));
                        }
                        TrayEvent::Quit => {
                            let _ = tray_tx.lock().unwrap().send(Msg::Ui(UiCommand::Quit));
                        }
                    }
                });
                system::watch_power(app::emitter(tx.clone()));
                let ctx = cc.egui_ctx.clone();
                let signal = Mutex::new(show_tx);
                instance.wait_show(move || {
                    popup::show_at(hwnd, None);
                    let _ = signal.lock().unwrap().send(Show::Main);
                    ctx.request_repaint();
                });
                std::mem::forget(instance);
                app::spawn_engine(rx, tx.clone(), settings, snapshot.clone(), tray, cc.egui_ctx.clone());
                Ok(Box::new(App {
                    popup: Popup::default(),
                    snapshot,
                    tx,
                    shows,
                    hwnd,
                    focused_once: false,
                    visible: false,
                    shown_at: std::time::Instant::now(),
                    started: std::time::Instant::now(),
                    frames: 0,
                    resizes: 0,
                    window_start: std::time::Instant::now(),
                }))
            }),
        );
        if let Err(e) = &result {
            system::log(&format!("window failed to open: {e}"));
        }
        result
    }
}

#[cfg(windows)]
fn main() -> eframe::Result {
    windows_main::main()
}

#[cfg(not(windows))]
fn main() {
    println!("audio-sink runs on Windows");
}
