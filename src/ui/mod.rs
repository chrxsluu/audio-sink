pub mod glyphs;
pub mod theme;

use crate::dither::{HISTORY_COLUMNS, history_mask};
use crate::settings::Settings;
use crate::update::{Release, UpdateState};
use crate::view::{Loudness, OutputView, Row, RowAction, Screen, Status, Tone};
use egui::{
    Align2, Color32, ColorImage, FontId, Key, Painter, Rect, Response, Role, Sense, Shape, Stroke, TextureHandle,
    TextureOptions, Ui, WidgetInfo, pos2, vec2,
};
use theme::{AMBER, BG, INK, MUTE, PAD, PAPER, RED};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpeakerState {
    pub on: bool,
    pub finishing: bool,
    pub pending: bool,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiCommand {
    SetSpeakerClass(bool),
    Switch(String),
    Connect(String),
    TurnOff(String),
    SetVolume(String, u8),
    ToggleMute,
    SetOutput(String, Option<crate::settings::OutputChoice>),
    SetLoudness(String, bool),
    RestartAudio,
    SetSwitches { start_with_windows: bool, allow_incoming: bool, reconnect: bool, fix_silence: bool },
    OpenBluetoothSettings,
    OpenLogFolder,
    CheckForUpdates,
    Update,
    Quit,
    Close,
    Visible(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Settings,
}

const METER_CELLS: (usize, usize) = (HISTORY_COLUMNS, 9);
const MAX_ROWS: usize = 6;

pub struct Popup {
    page: Page,
    settings_direct: bool,
    clear_focus: bool,
    output_open: bool,
    credits_open: bool,
    meter: Option<TextureHandle>,
}

impl Default for Popup {
    fn default() -> Self {
        Popup { page: Page::Main, settings_direct: false, clear_focus: false, output_open: false, credits_open: false, meter: None }
    }
}

impl Popup {
    pub fn open_settings(&mut self) {
        self.go(Page::Settings);
        self.settings_direct = true;
    }

    pub fn reset(&mut self) {
        self.go(Page::Main);
    }

    pub fn open_output_list(&mut self) {
        self.output_open = true;
    }

    pub fn open_credits(&mut self) {
        self.credits_open = true;
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.output_open = false;
        self.settings_direct = false;
        self.clear_focus = true;
    }

    pub fn show(&mut self, ui: &mut Ui, screen: &Screen, settings: &Settings, speaker: SpeakerState, update: &UpdateState, version: &str, hotkey_ok: bool) -> Vec<UiCommand> {
        let mut cmds = Vec::new();
        if std::mem::take(&mut self.clear_focus)
            && let Some(id) = ui.memory(|m| m.focused())
        {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            if self.output_open {
                self.output_open = false;
            } else if self.page == Page::Settings && !self.settings_direct {
                self.go(Page::Main);
            } else {
                cmds.push(UiCommand::Close);
            }
        }
        let frame = egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 16, right: 16, top: 14, bottom: 16 }).show(ui, |ui| {
            ui.set_width(theme::WIDTH - 2.0 * PAD);
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            match self.page {
                Page::Main => self.main(ui, screen, &mut cmds),
                Page::Settings => self.settings(ui, settings, speaker, update, version, hotkey_ok, &mut cmds),
            }
        });
        dotted_rect(ui.painter(), frame.response.rect.shrink(0.5), INK);
        cmds
    }

    fn main(&mut self, ui: &mut Ui, screen: &Screen, cmds: &mut Vec<UiCommand>) {
        let row = vec2(ui.available_width(), 28.0);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new("audio-sink").font(theme::strong(14.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, "Settings", glyphs::gear).clicked() {
                    self.go(Page::Settings);
                }
            });
        });
        ui.add_space(10.0);
        let history = if let Screen::Current { history, .. } = screen { Some(history.as_slice()) } else { None };
        self.meter(ui, history);
        ui.add_space(14.0);
        match screen {
            Screen::NoBluetooth => {
                let response = ui
                    .horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 26.0), Sense::hover());
                        glyphs::cross(ui.painter(), rect.center(), 5.0, RED);
                        ui.add_space(4.0);
                        painted_text(ui, "Bluetooth is off", theme::strong(20.0), RED);
                    })
                    .response;
                response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Bluetooth is off"));
                ui.add_space(16.0);
                if button(ui, "Open Bluetooth settings", false, vec2(ui.available_width(), 36.0)).clicked() {
                    cmds.push(UiCommand::OpenBluetoothSettings);
                }
            }
            Screen::NoDevices => {
                truncated(ui, "No paired sources", theme::strong(20.0), MUTE, Role::Heading);
                ui.add_space(16.0);
                if button(ui, "Pair a device", false, vec2(ui.available_width(), 36.0)).clicked() {
                    cmds.push(UiCommand::OpenBluetoothSettings);
                }
                ui.add_space(12.0);
                if link(ui, "Can't find this PC from your device?").clicked() {
                    self.go(Page::Settings);
                }
            }
            Screen::Nothing { status, rows } => {
                truncated(ui, "Nothing playing", theme::strong(20.0), MUTE, Role::Heading);
                if let Some(status) = status {
                    ui.add_space(2.0);
                    status_line(ui, status);
                }
                ui.add_space(18.0);
                device_rows(ui, "Sources", rows, cmds);
            }
            Screen::Current { id, name, volume, muted, output, loudness, status, restart_busy, rows, .. } => {
                truncated(ui, name, theme::strong(20.0), INK, Role::Heading);
                ui.add_space(2.0);
                status_line(ui, status);
                ui.add_space(16.0);
                let (moved, toggled) = volume_row(ui, *volume, *muted, name);
                if let Some(v) = moved {
                    cmds.push(UiCommand::SetVolume(id.clone(), v));
                }
                if toggled {
                    cmds.push(UiCommand::ToggleMute);
                }
                ui.add_space(12.0);
                if let Some(choice) = self.output_picker(ui, name, output) {
                    cmds.push(UiCommand::SetOutput(id.clone(), choice));
                }
                ui.add_space(8.0);
                if loudness_row(ui, *loudness) {
                    cmds.push(UiCommand::SetLoudness(id.clone(), *loudness == Loudness::Off));
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    let label = if *restart_busy { "Restarting…" } else { "Restart audio" };
                    if button(ui, label, *restart_busy, vec2(w, 36.0)).clicked() && !restart_busy {
                        cmds.push(UiCommand::RestartAudio);
                    }
                    if button(ui, "Turn off", false, vec2(w, 36.0)).clicked() {
                        cmds.push(UiCommand::TurnOff(id.clone()));
                    }
                });
                if !rows.is_empty() {
                    ui.add_space(18.0);
                    device_rows(ui, "Switch to", rows, cmds);
                }
            }
        }
    }

    fn meter(&mut self, ui: &mut Ui, history: Option<&[f32]>) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
        let full = rect.expand2(vec2(PAD, 0.0));
        let (w, h) = METER_CELLS;
        let mask = match history {
            Some(levels) => history_mask(levels, w, h),
            None => vec![false; w * h],
        };
        let pixels = mask.iter().map(|lit| if *lit { INK } else { BG }).collect();
        let image = ColorImage::new([w, h], pixels);
        match &mut self.meter {
            Some(tex) => tex.set(image, TextureOptions::NEAREST),
            None => self.meter = Some(ui.ctx().load_texture("meter", image, TextureOptions::NEAREST)),
        }
        if let Some(tex) = &self.meter {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().with_clip_rect(full).image(tex.id(), full, uv, Color32::WHITE);
        }
    }

    fn output_picker(&mut self, ui: &mut Ui, source: &str, output: &OutputView) -> Option<Option<crate::settings::OutputChoice>> {
        let mut picked = None;
        let mut field_id = None;
        let mut field_rect = Rect::NOTHING;
        ui.horizontal(|ui| {
            let (label_rect, _) = ui.allocate_exact_size(vec2(56.0, 32.0), Sense::hover());
            ui.painter().text(label_rect.left_center(), Align2::LEFT_CENTER, "Output", theme::small(), MUTE);
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
            field_id = Some(response.id);
            field_rect = rect;
            let open = self.output_open;
            response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{source} output, {}", output.label)));
            ui.ctx().accesskit_node_builder(response.id, |b| b.set_expanded(open));
            if response.clicked() {
                self.output_open = !self.output_open;
            }
            let painter = ui.painter();
            if response.hovered() || self.output_open {
                painter.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, INK), egui::StrokeKind::Middle);
            } else {
                dotted_rect(painter, rect.shrink(0.5), INK);
            }
            let text_rect = Rect::from_min_max(rect.min + vec2(10.0, 0.0), rect.max - vec2(30.0, 0.0));
            let mut job = egui::text::LayoutJob::simple_singleline(output.label.clone(), theme::body(), INK);
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_rect.width());
            let galley = ui.painter().layout_job(job);
            let elided = galley.size().x >= text_rect.width() - 1.0;
            ui.painter().galley(pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0), galley, INK);
            glyphs::chevron_down(ui.painter(), Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(16.0, 16.0)), INK);
            focus_ring(ui, &response);
            if elided {
                response.on_hover_text(&output.label);
            }
        });
        if self.output_open {
            let row_h = 28.0;
            let list_h = row_h * output.choices.len() as f32 + 2.0;
            let screen = ui.ctx().content_rect();
            let below = screen.bottom() - field_rect.bottom() - 4.0;
            let above = field_rect.top() - screen.top() - 4.0;
            let (top, room) = if list_h <= below || below >= above {
                (field_rect.bottom() + 2.0, below)
            } else {
                (field_rect.top() - 2.0 - list_h.min(above), above)
            };
            let width = field_rect.width();
            let shown = egui::Area::new(ui.scope_id().with("output-list"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos2(field_rect.left(), top))
                .show(ui.ctx(), |ui| {
                    let frame = Rect::from_min_size(ui.cursor().min, vec2(width, list_h.min(room)));
                    ui.painter().rect_filled(frame, 0.0, BG);
                    ui.painter().rect_stroke(frame.shrink(0.5), 0.0, Stroke::new(1.0, INK), egui::StrokeKind::Middle);
                    egui::ScrollArea::vertical().max_height(room - 2.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.add_space(1.0);
                        for row in &output.choices {
                            let sense = if row.available { Sense::click() } else { Sense::hover() };
                            let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), sense);
                            response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, row.available, row.selected, &row.label));
                            let color = if row.selected || (row.available && (response.hovered() || response.has_focus())) { INK } else { MUTE };
                            if row.selected {
                                ui.painter().rect_filled(Rect::from_center_size(pos2(rect.left() + 11.0, rect.center().y), vec2(8.0, 8.0)), 0.0, INK);
                            }
                            let mut job = egui::text::LayoutJob::simple_singleline(row.label.clone(), theme::body(), color);
                            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 34.0);
                            let galley = ui.painter().layout_job(job);
                            ui.painter().galley(pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, color);
                            if row.choice != output.choices.last().map(|r| r.choice.clone()).unwrap_or_default() {
                                dotted_hline(ui.painter(), rect.left() + 6.0, rect.right() - 6.0, rect.bottom() - 1.0);
                            }
                            focus_ring(ui, &response);
                            if response.clicked() {
                                picked = Some(row.choice.clone());
                            }
                        }
                    });
                });
            let area = field_rect.union(shown.response.rect);
            let clicked_outside = ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !area.contains(p)));
            if picked.is_some() || clicked_outside {
                self.output_open = false;
            }
            if let (Some(_), Some(id)) = (&picked, field_id) {
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        picked
    }

    fn settings(&mut self, ui: &mut Ui, settings: &Settings, speaker: SpeakerState, update: &UpdateState, version: &str, hotkey_ok: bool, cmds: &mut Vec<UiCommand>) {
        ui.horizontal(|ui| {
            if icon_button(ui, "Back", glyphs::back).clicked() {
                self.go(Page::Main);
            }
            ui.add_space(2.0);
            ui.label(egui::RichText::new("Settings").font(theme::strong(14.0)));
        });
        ui.add_space(14.0);
        let mut s = (settings.start_with_windows, settings.allow_incoming, settings.reconnect, settings.fix_silence);
        let options: [(&mut bool, &str, &str); 4] = [
            (&mut s.0, "Start with Windows", "Runs in the tray when you sign in."),
            (&mut s.1, "Let devices connect on their own", "A paired device can start playing here without a click on the PC."),
            (&mut s.2, "Reconnect after a drop", "Tries again for about a minute if the link drops."),
            (&mut s.3, "Fix silent audio", "Restarts the sound when a device says it's playing but nothing comes through."),
        ];
        let mut changed = false;
        dotted_hline(ui.painter(), ui.cursor().min.x, ui.cursor().min.x + ui.available_width(), ui.cursor().min.y);
        for (value, title, hint) in options {
            changed |= checkbox(ui, value, title, hint);
        }
        if changed {
            cmds.push(UiCommand::SetSwitches {
                start_with_windows: s.0,
                allow_incoming: s.1,
                reconnect: s.2,
                fix_silence: s.3,
            });
        }
        let mut on = speaker.on;
        let hint = if speaker.pending {
            "Waiting for admin approval…"
        } else if speaker.failed {
            "Not changed: Windows didn't give admin rights."
        } else if speaker.finishing {
            "Restart the PC to finish."
        } else {
            "Lets TVs and streaming sticks that only list speakers find this PC. Asks for admin rights."
        };
        if checkbox(ui, &mut on, "Show this PC as a speaker", hint) && !speaker.pending {
            cmds.push(UiCommand::SetSpeakerClass(on));
        }
        ui.add_space(12.0);
        let hotkey = if hotkey_ok {
            "Ctrl+Alt+M mutes and unmutes the playing source."
        } else {
            "Another app uses Ctrl+Alt+M. Mute from the tray menu or the popup, or close that app and restart audio-sink."
        };
        for line in [hotkey, "Even out loudness is under Output while a device plays."] {
            ui.label(egui::RichText::new(line).font(theme::small()).color(MUTE));
            ui.add_space(6.0);
        }
        ui.add_space(8.0);
        for (label, cmd) in [
            ("Pair a new device", UiCommand::OpenBluetoothSettings),
            ("Open log folder", UiCommand::OpenLogFolder),
            ("Quit audio-sink", UiCommand::Quit),
        ] {
            if link(ui, label).clicked() {
                cmds.push(cmd);
            }
            ui.add_space(6.0);
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.label(egui::RichText::new(format!("v{version} · ")).font(theme::small()).color(MUTE));
            match update {
                UpdateState::Checking => {
                    ui.label(egui::RichText::new("Checking…").font(theme::small()).color(MUTE));
                }
                UpdateState::Installing(_, percent) => {
                    ui.label(egui::RichText::new(format!("Updating… {percent}%")).font(theme::small()).color(MUTE));
                }
                UpdateState::Available(Release { version, .. }) => {
                    if footer_button(ui, &format!("Update to v{version}"), INK).clicked() {
                        cmds.push(UiCommand::Update);
                    }
                }
                UpdateState::InstallFailed(_) => {
                    if footer_button(ui, "Update failed, retry", INK).clicked() {
                        cmds.push(UiCommand::Update);
                    }
                }
                _ => {
                    let text = match update {
                        UpdateState::UpToDate => "Up to date",
                        UpdateState::Failed => "Couldn't check",
                        _ => "Check for updates",
                    };
                    if footer_button(ui, text, MUTE).clicked() {
                        cmds.push(UiCommand::CheckForUpdates);
                    }
                }
            }
            ui.label(egui::RichText::new(" · ").font(theme::small()).color(MUTE));
            let credits = footer_button(ui, "Credits", MUTE);
            ui.ctx().accesskit_node_builder(credits.id, |b| b.set_expanded(self.credits_open));
            if credits.clicked() {
                self.credits_open = !self.credits_open;
            }
        });
        if self.credits_open {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("based on AudioPlaybackConnector (ysc3839) and AudioPlaybackConnector2 (N0ahTM), MIT")
                    .font(theme::small())
                    .color(MUTE),
            );
        }
    }
}

fn footer_button(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), theme::small(), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let color = if response.hovered() || response.has_focus() { INK } else { color };
    let text_top = rect.center().y - galley.size().y / 2.0;
    let underline = text_top + galley.size().y + 1.5;
    ui.painter().galley(pos2(rect.left(), text_top), galley, color);
    ui.painter().line_segment([pos2(rect.left(), underline), pos2(rect.right(), underline)], Stroke::new(1.0, color));
    focus_ring(ui, &response);
    response
}

fn dotted_hline(painter: &Painter, x0: f32, x1: f32, y: f32) {
    painter.extend(Shape::dotted_line(&[pos2(x0, y + 0.5), pos2(x1, y + 0.5)], INK, 2.0, 0.5));
}

fn dotted_rect(painter: &Painter, r: Rect, color: Color32) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(Shape::dotted_line(&pts.map(|p| p + vec2(0.5, 0.5)), color, 2.0, 0.5));
}

fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.expand(3.0), 0.0, Stroke::new(2.0, INK), egui::StrokeKind::Middle);
    }
}

fn button(ui: &mut Ui, label: &str, filled: bool, size: egui::Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, !filled, label));
    let painter = ui.painter();
    if filled {
        painter.rect_filled(rect, 0.0, INK);
    } else if response.hovered() {
        painter.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, INK), egui::StrokeKind::Middle);
    } else {
        dotted_rect(painter, rect.shrink(0.5), INK);
    }
    let color = if filled { BG } else { INK };
    painter.text(rect.center(), Align2::CENTER_CENTER, label, theme::body(), color);
    focus_ring(ui, &response);
    response
}

fn icon_button(ui: &mut Ui, label: &str, draw: fn(&Painter, Rect, Color32)) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    if response.hovered() {
        ui.painter().rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, INK), egui::StrokeKind::Middle);
    } else {
        dotted_rect(ui.painter(), rect.shrink(0.5), INK);
    }
    draw(ui.painter(), rect, INK);
    focus_ring(ui, &response);
    response
}

fn link(ui: &mut Ui, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), theme::body(), MUTE);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let color = if response.hovered() || response.has_focus() { INK } else { MUTE };
    ui.painter().text(rect.left_top(), Align2::LEFT_TOP, label, theme::body(), color);
    let y = rect.top() + galley.size().y + 1.5;
    ui.painter().line_segment([pos2(rect.left(), y), pos2(rect.left() + galley.size().x, y)], Stroke::new(1.0, color));
    focus_ring(ui, &response);
    response
}

fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Normal => MUTE,
        Tone::Progress => AMBER,
        Tone::Problem => RED,
    }
}

fn glyph(painter: &Painter, tone: Tone, center: egui::Pos2) {
    match tone {
        Tone::Progress => glyphs::ring(painter, center, 4.5, AMBER),
        Tone::Problem => glyphs::cross(painter, center, 3.5, RED),
        Tone::Normal => {}
    }
}

fn tone_font(tone: Tone) -> FontId {
    if tone == Tone::Normal { theme::body() } else { theme::strong(14.0) }
}

fn painted_text(ui: &mut Ui, text: &str, font: FontId, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.into(), font, color);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

fn status_line(ui: &mut Ui, status: &Status) {
    let response = ui
        .horizontal(|ui| {
            if status.chip {
                let galley = ui.painter().layout_no_wrap("PLAYING".into(), theme::strong(12.0), BG);
                let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 2.0), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, PAPER);
                ui.painter().galley(rect.min + vec2(6.0, 1.0), galley, BG);
                ui.add_space(2.0);
            }
            if status.tone != Tone::Normal {
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
                glyph(ui.painter(), status.tone, rect.center());
            }
            if !status.text.is_empty() {
                painted_text(ui, &status.text, tone_font(status.tone), tone_color(status.tone));
            }
        })
        .response;
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &status.a11y));
}

fn truncated(ui: &mut Ui, text: &str, font: FontId, color: Color32, role: Role) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    response.widget_info(|| WidgetInfo::labeled(role, true, text));
}

fn volume_row(ui: &mut Ui, value: u8, muted: bool, name: &str) -> (Option<u8>, bool) {
    let mut out = None;
    let mut toggled = false;
    let ink = if muted { MUTE } else { INK };
    ui.horizontal(|ui| {
        let width = ui.available_width() - 120.0;
        let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click_and_drag());
        let mut v = value as i32;
        if let Some(p) = response.interact_pointer_pos()
            && (response.dragged() || response.clicked())
        {
            v = (((p.x - rect.left()) / rect.width()) * 100.0).round() as i32;
        }
        if response.has_focus() {
            let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
            ui.input(|i| {
                for (key, delta) in [(Key::ArrowRight, 1), (Key::ArrowUp, 1), (Key::ArrowLeft, -1), (Key::ArrowDown, -1), (Key::PageUp, 10), (Key::PageDown, -10)] {
                    if i.key_pressed(key) {
                        v += delta;
                    }
                }
                if i.key_pressed(Key::Home) {
                    v = 0;
                }
                if i.key_pressed(Key::End) {
                    v = 100;
                }
            });
        }
        let v = v.clamp(0, 100) as u8;
        if v != value {
            out = Some(v);
        }
        response.widget_info(|| WidgetInfo::slider(true, v as f64, format!("{name} volume")));
        let painter = ui.painter();
        let y = rect.center().y;
        painter.extend(Shape::dotted_line(&[pos2(rect.left(), y + 0.5), pos2(rect.right(), y + 0.5)], ink, 2.0, 0.5));
        let x = rect.left() + rect.width() * v as f32 / 100.0;
        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), y - 1.0), pos2(x, y + 2.0)), 0.0, ink);
        painter.rect_filled(Rect::from_center_size(pos2(x, y), vec2(10.0, 16.0)), 0.0, ink);
        focus_ring(ui, &response);
        let (num, _) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::hover());
        ui.painter().text(num.right_center(), Align2::RIGHT_CENTER, v.to_string(), theme::strong(14.0), ink);
        toggled = button(ui, if muted { "Unmute" } else { "Mute" }, false, vec2(72.0, 28.0)).clicked();
    });
    (out, toggled)
}

fn device_rows(ui: &mut Ui, title: &str, rows: &[Row], cmds: &mut Vec<UiCommand>) {
    ui.label(egui::RichText::new(title).font(theme::small()).color(MUTE));
    ui.add_space(6.0);
    let mut draw = |ui: &mut Ui| {
        let (x0, x1) = (ui.cursor().min.x, ui.cursor().min.x + ui.available_width());
        dotted_hline(ui.painter(), x0, x1, ui.cursor().min.y);
        for row in rows {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let action = match row.action {
                    RowAction::Switch => "Switch",
                    RowAction::Connect => "Connect",
                };
                let right = 80.0;
                ui.allocate_ui(vec2(ui.available_width() - right, 20.0), |ui| {
                    ui.horizontal(|ui| {
                        truncated(ui, &row.name, theme::body(), INK, Role::Label);
                        if !row.status.is_empty() {
                            ui.add_space(4.0);
                            painted_text(ui, &row.status, theme::body(), MUTE);
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if row.status.is_empty() {
                        format!("{action} {}", row.name)
                    } else {
                        format!("{action} {} ({})", row.name, row.status)
                    };
                    let r = link(ui, action);
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                    if r.clicked() {
                        cmds.push(match row.action {
                            RowAction::Switch => UiCommand::Switch(row.id.clone()),
                            RowAction::Connect => UiCommand::Connect(row.id.clone()),
                        });
                    }
                });
            });
            ui.add_space(8.0);
            dotted_hline(ui.painter(), x0, x1, ui.cursor().min.y);
        }
    };
    if rows.len() > MAX_ROWS {
        let height = MAX_ROWS as f32 * 37.0;
        egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, draw);
    } else {
        draw(ui);
    }
}

fn loudness_row(ui: &mut Ui, loudness: Loudness) -> bool {
    const TITLE: &str = "Even out loudness";
    const HINT: &str = "Brings quiet voices up and loud scenes down. On Windows default, this adds a few milliseconds of delay.";
    const FAILING: &str = "Not working right now, trying again";
    let (on, failing) = (loudness != Loudness::Off, loudness == Loudness::Failing);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), if failing { 46.0 } else { 28.0 }), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, TITLE));
    ui.ctx().accesskit_node_builder(response.id, |b| b.set_description(if failing { format!("{FAILING}. {HINT}") } else { HINT.into() }));
    let painter = ui.painter();
    check_mark(painter, rect.min + vec2(0.0, 6.0), on);
    painter.text(rect.min + vec2(28.0, 14.0), Align2::LEFT_CENTER, TITLE, theme::body(), INK);
    if failing {
        glyph(painter, Tone::Progress, rect.min + vec2(34.0, 35.0));
        painter.text(rect.min + vec2(46.0, 35.0), Align2::LEFT_CENTER, FAILING, theme::strong(12.0), AMBER);
    }
    focus_ring(ui, &response);
    if response.has_focus() && !response.hovered() {
        response.show_tooltip_ui(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.label(HINT);
        });
    }
    response.on_hover_text(HINT).clicked()
}

fn check_mark(painter: &Painter, min: egui::Pos2, on: bool) {
    let bx = Rect::from_min_size(min, vec2(16.0, 16.0));
    painter.rect_stroke(bx, 0.0, Stroke::new(1.0, INK), egui::StrokeKind::Inside);
    if on {
        painter.rect_filled(bx.shrink(4.0), 0.0, INK);
    }
}

fn checkbox(ui: &mut Ui, value: &mut bool, title: &str, hint: &str) -> bool {
    let top = ui.cursor().min.y;
    let width = ui.available_width();
    let hint_galley = ui.painter().layout(hint.into(), theme::small(), MUTE, width - 28.0);
    let height = 10.0 + 18.0 + hint_galley.size().y + 10.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.clicked() {
        *value = !*value;
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *value, title));
    ui.ctx().accesskit_node_builder(response.id, |b| b.set_description(hint));
    let painter = ui.painter();
    check_mark(painter, pos2(rect.left(), top + 12.0), *value);
    painter.text(pos2(rect.left() + 28.0, top + 10.0), Align2::LEFT_TOP, title, theme::body(), INK);
    painter.galley(pos2(rect.left() + 28.0, top + 30.0), hint_galley, MUTE);
    dotted_hline(painter, rect.left(), rect.right(), rect.bottom() - 1.0);
    focus_ring(ui, &response);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{OutputDevice, output_view};
    use egui::{Event, Modifiers, RawInput};

    fn press(key: Key) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
            .to_vec()
    }

    fn frame(ctx: &egui::Context, popup: &mut Popup, screen: &Screen, speaker: SpeakerState, update: &UpdateState, events: Vec<Event>) -> (Vec<UiCommand>, egui::accesskit::TreeUpdate) {
        frame_with(ctx, popup, screen, speaker, update, true, events)
    }

    fn frame_with(ctx: &egui::Context, popup: &mut Popup, screen: &Screen, speaker: SpeakerState, update: &UpdateState, hotkey_ok: bool, events: Vec<Event>) -> (Vec<UiCommand>, egui::accesskit::TreeUpdate) {
        let mut cmds = vec![];
        let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
            cmds = popup.show(ui, screen, &Settings::default(), speaker, update, "1.0.0", hotkey_ok);
        });
        out.textures_delta.clear();
        (cmds, out.platform_output.accesskit_update.expect("accesskit is on"))
    }

    fn node<'a>(tree: &'a egui::accesskit::TreeUpdate, label: &str) -> Option<&'a egui::accesskit::Node> {
        tree.nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some(label))
    }

    fn click(tree: &egui::accesskit::TreeUpdate, label: &str) -> Vec<Event> {
        let b = node(tree, label).and_then(|n| n.bounds()).unwrap_or_else(|| panic!("no {label}"));
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        vec![Event::PointerMoved(at), button(true), button(false)]
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.enable_accesskit();
        ctx
    }

    fn settings_frame(ctx: &egui::Context, popup: &mut Popup, update: &UpdateState, events: Vec<Event>) -> (Vec<UiCommand>, egui::accesskit::TreeUpdate) {
        frame(ctx, popup, &Screen::NoDevices, SpeakerState::default(), update, events)
    }

    fn click_footer(update: UpdateState, label: &str) -> Vec<UiCommand> {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let (_, tree) = settings_frame(&ctx, &mut popup, &update, vec![]);
        settings_frame(&ctx, &mut popup, &update, click(&tree, label)).0
    }

    #[test]
    fn clicking_check_for_updates_asks_for_a_check() {
        let cmds = click_footer(UpdateState::Idle, "Check for updates");
        assert!(cmds.contains(&UiCommand::CheckForUpdates), "{cmds:?}");
    }

    fn release() -> Release {
        Release { version: "1.5.0".into(), sha256: "0".repeat(64), size: 1 }
    }

    #[test]
    fn an_available_update_installs_on_click() {
        let cmds = click_footer(UpdateState::Available(release()), "Update to v1.5.0");
        assert!(cmds.contains(&UiCommand::Update), "{cmds:?}");
    }

    #[test]
    fn updating_shows_progress_and_is_not_clickable() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let update = UpdateState::Installing(release(), 42);
        let (_, tree) = settings_frame(&ctx, &mut popup, &update, vec![]);
        assert!(node(&tree, "Updating… 42%").is_none(), "must not be a button");
        let drawn = tree.nodes.iter().map(|(_, n)| n).find(|n| n.value() == Some("Updating… 42%")).expect("progress is drawn");
        assert_ne!(drawn.role(), egui::accesskit::Role::Button);
        let b = drawn.bounds().expect("bounds");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let (cmds, _) = settings_frame(&ctx, &mut popup, &update, vec![Event::PointerMoved(at), button(true), button(false)]);
        assert!(cmds.is_empty(), "{cmds:?}");
    }

    #[test]
    fn a_failed_update_can_be_retried() {
        let cmds = click_footer(UpdateState::InstallFailed(release()), "Update failed, retry");
        assert!(cmds.contains(&UiCommand::Update), "{cmds:?}");
    }

    #[test]
    fn checking_is_not_clickable() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let (_, tree) = settings_frame(&ctx, &mut popup, &UpdateState::Checking, vec![]);
        for label in ["Check for updates", "Up to date", "Couldn't check"] {
            assert!(node(&tree, label).is_none(), "{label}");
        }
        let drawn = tree.nodes.iter().map(|(_, n)| n).find(|n| n.value() == Some("Checking…")).expect("Checking… is drawn");
        assert_ne!(drawn.role(), egui::accesskit::Role::Button);
    }

    #[test]
    fn clicking_up_to_date_checks_again() {
        let cmds = click_footer(UpdateState::UpToDate, "Up to date");
        assert!(cmds.contains(&UiCommand::CheckForUpdates), "{cmds:?}");
    }

    #[test]
    fn a_failed_manual_check_can_be_retried() {
        let cmds = click_footer(UpdateState::Failed, "Couldn't check");
        assert!(cmds.contains(&UiCommand::CheckForUpdates), "{cmds:?}");
    }

    #[test]
    fn ticking_show_as_speaker_asks_to_change_the_bluetooth_class() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let off = SpeakerState::default();
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, off, &UpdateState::Idle, vec![]);
        let (cmds, _) = frame(&ctx, &mut popup, &Screen::NoDevices, off, &UpdateState::Idle, click(&tree, "Show this PC as a speaker"));
        assert!(cmds.contains(&UiCommand::SetSpeakerClass(true)), "{cmds:?}");
    }

    fn playing(muted: bool, loudness: Loudness) -> Screen {
        Screen::Current {
            id: "tv".into(),
            name: "TV".into(),
            volume: 70,
            muted,
            output: output_view(None, &[], "Speakers"),
            loudness,
            status: Status { text: String::new(), tone: Tone::Normal, chip: true, a11y: "Playing".into() },
            history: vec![],
            restart_busy: false,
            rows: vec![],
        }
    }

    #[test]
    fn the_button_mutes_and_unmutes() {
        for (muted, label) in [(false, "Mute"), (true, "Unmute")] {
            let ctx = setup();
            let mut popup = Popup::default();
            let off = SpeakerState::default();
            let (_, tree) = frame(&ctx, &mut popup, &playing(muted, Loudness::Off), off, &UpdateState::Idle, vec![]);
            let (cmds, _) = frame(&ctx, &mut popup, &playing(muted, Loudness::Off), off, &UpdateState::Idle, click(&tree, label));
            assert_eq!(cmds, vec![UiCommand::ToggleMute], "{label}");
        }
    }

    #[test]
    fn settings_say_when_the_hotkey_is_taken() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        for (ok, line) in [
            (true, "Ctrl+Alt+M mutes and unmutes the playing source."),
            (false, "Another app uses Ctrl+Alt+M. Mute from the tray menu or the popup, or close that app and restart audio-sink."),
        ] {
            let (_, tree) = frame_with(&ctx, &mut popup, &Screen::NoDevices, SpeakerState::default(), &UpdateState::Idle, ok, vec![]);
            assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(line)), "{line}");
        }
    }

    #[test]
    fn clicking_even_out_loudness_flips_it_for_the_playing_device() {
        for (loudness, want) in [(Loudness::Off, true), (Loudness::On, false), (Loudness::Failing, false)] {
            let ctx = setup();
            let mut popup = Popup::default();
            let off = SpeakerState::default();
            let screen = playing(false, loudness);
            let (_, tree) = frame(&ctx, &mut popup, &screen, off, &UpdateState::Idle, vec![]);
            let failing = node(&tree, "Even out loudness").and_then(|n| n.description()).is_some_and(|d| d.starts_with("Not working right now"));
            assert_eq!(failing, loudness == Loudness::Failing);
            let (cmds, _) = frame(&ctx, &mut popup, &screen, off, &UpdateState::Idle, click(&tree, "Even out loudness"));
            assert_eq!(cmds, vec![UiCommand::SetLoudness("tv".into(), want)], "{loudness:?}");
        }
    }

    #[test]
    fn tabbing_to_even_out_loudness_explains_it_inside_the_popup() {
        let ctx = setup();
        let mut popup = Popup::default();
        let hint = "Brings quiet voices up and loud scenes down. On Windows default, this adds a few milliseconds of delay.";
        let explained = (0..12).find_map(|_| {
            frame(&ctx, &mut popup, &playing(false, Loudness::Off), SpeakerState::default(), &UpdateState::Idle, press(Key::Tab));
            let (_, tree) = frame(&ctx, &mut popup, &playing(false, Loudness::Off), SpeakerState::default(), &UpdateState::Idle, vec![]);
            let on_row = tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.label() == Some("Even out loudness"));
            on_row.then(|| tree.nodes.iter().find(|(_, n)| n.value() == Some(hint)).and_then(|(_, n)| n.bounds()))
        });
        let shown = explained.expect("the row takes focus").expect("the hint shows");
        assert!(shown.x1 - shown.x0 <= f64::from(theme::WIDTH - 2.0 * PAD), "{shown:?}");
    }

    #[test]
    fn after_the_change_the_option_says_how_to_finish() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, SpeakerState { on: true, finishing: true, ..SpeakerState::default() }, &UpdateState::Idle, vec![]);
        let option = node(&tree, "Show this PC as a speaker").expect("option");
        assert_eq!(option.description(), Some("Restart the PC to finish."));
    }

    #[test]
    fn while_waiting_for_admin_approval_clicks_do_nothing() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let waiting = SpeakerState { pending: true, ..SpeakerState::default() };
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, waiting, &UpdateState::Idle, vec![]);
        assert_eq!(node(&tree, "Show this PC as a speaker").and_then(|n| n.description()), Some("Waiting for admin approval…"));
        let (cmds, _) = frame(&ctx, &mut popup, &Screen::NoDevices, waiting, &UpdateState::Idle, click(&tree, "Show this PC as a speaker"));
        assert!(!cmds.iter().any(|c| matches!(c, UiCommand::SetSpeakerClass(_))), "{cmds:?}");
    }

    #[test]
    fn a_refused_change_says_so() {
        let ctx = setup();
        let mut popup = Popup::default();
        popup.open_settings();
        let refused = SpeakerState { failed: true, ..SpeakerState::default() };
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, refused, &UpdateState::Idle, vec![]);
        assert_eq!(
            node(&tree, "Show this PC as a speaker").and_then(|n| n.description()),
            Some("Not changed: Windows didn't give admin rights.")
        );
    }

    #[test]
    fn no_paired_sources_links_to_the_speaker_option() {
        let ctx = setup();
        let mut popup = Popup::default();
        let off = SpeakerState::default();
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, off, &UpdateState::Idle, vec![]);
        frame(&ctx, &mut popup, &Screen::NoDevices, off, &UpdateState::Idle, click(&tree, "Can't find this PC from your device?"));
        let (_, tree) = frame(&ctx, &mut popup, &Screen::NoDevices, off, &UpdateState::Idle, vec![]);
        assert!(node(&tree, "Show this PC as a speaker").is_some());
    }

    #[test]
    fn opening_the_output_list_keeps_the_popup_height() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let outputs = [("spk", "Speakers"), ("hp", "Headphones")].map(|(id, name)| OutputDevice { id: id.into(), name: name.into() });
        let view = output_view(None, &outputs, "Speakers");
        let mut popup = Popup::default();
        let mut heights = vec![];
        for open in [false, true, true] {
            if open {
                popup.open_output_list();
            }
            let mut frame = ctx.run_ui(RawInput::default(), |ui| {
                let _ = popup.output_picker(ui, "TV", &view);
                heights.push(ui.min_rect().height());
            });
            frame.textures_delta.clear();
        }
        assert_eq!(heights[0], heights[2]);
    }

    #[test]
    fn arrow_keys_walk_the_output_list() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let outputs = [("spk", "Speakers"), ("hp", "Headphones")].map(|(id, name)| OutputDevice { id: id.into(), name: name.into() });
        let view = output_view(None, &outputs, "Speakers");
        let mut popup = Popup::default();
        popup.open_output_list();
        let mut picked = None;
        for events in [vec![], press(Key::Tab), press(Key::ArrowDown), press(Key::ArrowDown), press(Key::Enter), vec![]] {
            let mut frame = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                if let Some(choice) = popup.output_picker(ui, "TV", &view) {
                    picked = Some(choice);
                }
            });
            frame.textures_delta.clear();
        }
        assert_eq!(picked, Some(view.choices[1].choice.clone()));
    }
}
