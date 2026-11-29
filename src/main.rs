#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aliases;
mod clock;
mod tray;
mod win32;
mod zones;

use std::io::Write;
use std::sync::mpsc::Receiver;

use chrono::Utc;
use eframe::egui::{self, Color32, FontId, Sense, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray::Cmd;
use win32::{Hwnd, PinMode};
use zones::{AddError, Hit, ZoneList};

const DEFAULT_OPACITY: u8 = 35;

/// Appends a line to `skydial-m0.log` next to the exe (and stderr). Errors are ignored.
pub fn log_line(msg: &str) {
    eprintln!("{msg}");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exe.with_file_name("skydial-m0.log"))
    {
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

/// Opacity percent -> background alpha. 0% maps to 1/255 (not 0) so the window stays
/// hit-testable and draggable (approved deviation).
fn opacity_to_alpha(pct: u8) -> u8 {
    let p = u32::from(pct.min(100));
    ((p * 255 + 50) / 100).max(1) as u8
}

const PAD: Vec2 = Vec2::new(14.0, 10.0);
const CLOCK_W: f32 = 270.0;
const PANEL_W: f32 = 340.0;
const EMPTY_W: f32 = 180.0;
const MAX_HITS_SHOWN: usize = 200;

struct AddPanel {
    query: String,
    results: Vec<Hit>,
    selected: Option<usize>,
    label: String,
    label_touched: bool,
    error: Option<&'static str>,
    focus: bool,
}

impl AddPanel {
    fn new() -> Self {
        AddPanel {
            query: String::new(),
            results: Vec::new(),
            selected: None,
            label: String::new(),
            label_touched: false,
            error: None,
            focus: true,
        }
    }
}

struct App {
    hwnd: Hwnd,
    tray: tray::Tray,
    rx: Receiver<String>,
    opacity: u8,
    mode: PinMode,
    visible: bool,
    zones: ZoneList,
    opts: clock::ClockOpts,
    panel: Option<AddPanel>,
    last_size: Vec2,
    first_frame_logged: bool,
    started: std::time::Instant,
    post_show_logged: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        let hwnd: Hwnd = match cc.window_handle().map_err(|e| e.to_string())?.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            other => return Err(format!("unexpected window handle {other:?}")),
        };
        let mode = PinMode::DesktopBottom;
        log_line(&format!("start: backend={}", backend_label(cc)));
        match win32::init_window(hwnd) {
            Ok(s) => log_line(&s),
            Err(e) => log_line(&format!("init_window failed: {e}")),
        }
        if let Err(e) = win32::set_pin_mode(hwnd, mode) {
            log_line(&format!("set_pin_mode failed: {e}"));
        }
        // Panel and menus assume light text on a dark surface whatever the system theme.
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let (tray, rx) = tray::Tray::new(cc.egui_ctx.clone(), mode)?;
        log_line(&win32::diagnostics(hwnd));
        Ok(App {
            hwnd,
            tray,
            rx,
            opacity: DEFAULT_OPACITY,
            mode,
            visible: true,
            zones: ZoneList::default(),
            opts: clock::ClockOpts::default(),
            panel: None,
            last_size: Vec2::ZERO,
            first_frame_logged: false,
            started: std::time::Instant::now(),
            post_show_logged: false,
        })
    }

    fn open_panel(&mut self) {
        if self.panel.is_none() {
            self.panel = Some(AddPanel::new());
        }
        if let Err(e) = win32::set_interactive(self.hwnd, true) {
            log_line(&format!("set_interactive(true) failed: {e}"));
        }
    }

    fn close_panel(&mut self) {
        self.panel = None;
        if let Err(e) = win32::set_interactive(self.hwnd, false) {
            log_line(&format!("set_interactive(false) failed: {e}"));
        }
    }

    fn handle(&mut self, ctx: &egui::Context, cmd: Cmd) {
        let res = match cmd {
            Cmd::ShowHide => {
                self.visible = !self.visible;
                win32::show_window(self.hwnd, self.visible)
            }
            Cmd::AddZone => {
                self.visible = true;
                let r = win32::show_window(self.hwnd, true);
                self.open_panel();
                r
            }
            Cmd::Pin(m) => {
                self.mode = m;
                let r = win32::set_pin_mode(self.hwnd, m);
                if r.is_err() {
                    self.mode = win32::current_mode();
                }
                self.tray.sync_pin(self.mode);
                r
            }
            Cmd::Opacity(p) => {
                self.opacity = p;
                Ok(())
            }
            Cmd::ClickThrough => {
                let on = self.tray.click_through_checked();
                // winit keeps its own WS_EX_TRANSPARENT/LAYERED state in sync this way.
                ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(on));
                log_line(&format!(
                    "click_through={on} via ViewportCommand::MousePassthrough"
                ));
                Ok(())
            }
            Cmd::Diagnostics => {
                log_line(&win32::diagnostics(self.hwnd));
                Ok(())
            }
            Cmd::Exit => {
                // Make sure a hidden window still processes the close request.
                let _ = win32::show_window(self.hwnd, true);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                Ok(())
            }
        };
        if let Err(e) = res {
            log_line(&format!("menu command failed: {e}"));
        }
    }

    /// Lays out the widget content and returns the window content width.
    fn content_ui(&mut self, ui: &mut egui::Ui) -> f32 {
        let mut close_panel = false;
        let mut open_panel = false;
        let mut width = CLOCK_W;
        if let Some(p) = &mut self.panel {
            width = PANEL_W;
            match panel_ui(ui, p, &mut self.zones) {
                PanelAction::Close => close_panel = true,
                PanelAction::None => {}
            }
        } else if self.zones.entries.is_empty() {
            width = EMPTY_W;
            let b = egui::Button::new(egui::RichText::new("Add time zone").color(Color32::WHITE))
                .fill(Color32::from_rgb(40, 70, 120));
            open_panel = ui.add(b).clicked();
        } else {
            let now = Utc::now();
            let local = chrono::Local;
            for z in &self.zones.entries {
                let v = clock::view(z.tz, &z.label, now, &local, self.opts);
                clock_row(ui, &v);
            }
            ui.ctx()
                .request_repaint_after(clock::next_redraw(now, self.opts));
        }
        if close_panel {
            self.close_panel();
        }
        if open_panel {
            self.open_panel();
        }
        width
    }
}

enum PanelAction {
    None,
    Close,
}

fn shadow_text(ui: &mut egui::Ui, s: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    let p = ui.painter();
    let shadow = p.layout_no_wrap(s.to_owned(), font.clone(), Color32::from_rgb(20, 20, 20));
    let main = p.layout_no_wrap(s.to_owned(), font, color);
    let (rect, _) = ui.allocate_exact_size(main.size(), Sense::hover());
    let p = ui.painter();
    p.galley(rect.min + Vec2::splat(1.0), shadow, Color32::BLACK);
    p.galley(rect.min, main, Color32::WHITE);
}

fn clock_row(ui: &mut egui::Ui, v: &clock::ClockView) {
    let dim = Color32::from_gray(210);
    ui.horizontal(|ui| {
        shadow_text(ui, &v.label, 15.0, Color32::WHITE);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            shadow_text(ui, &v.time, 20.0, Color32::WHITE);
        });
    });
    ui.horizontal(|ui| {
        shadow_text(ui, &format!("{}  |  {}", v.date, v.offset), 11.0, dim);
        let marker = match v.day {
            clock::Day::Same => None,
            clock::Day::Yesterday => Some("Yesterday"),
            clock::Day::Tomorrow => Some("Tomorrow"),
        };
        if let Some(m) = marker {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                shadow_text(ui, m, 11.0, Color32::from_rgb(255, 190, 80));
            });
        }
    });
    ui.add_space(6.0);
}

fn panel_ui(ui: &mut egui::Ui, p: &mut AddPanel, zones: &mut ZoneList) -> PanelAction {
    let mut action = PanelAction::None;
    egui::Frame::new()
        .fill(Color32::from_rgb(28, 30, 36))
        .corner_radius(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.label(egui::RichText::new("Add time zone").strong());
            let r = ui.add(
                egui::TextEdit::singleline(&mut p.query)
                    .hint_text("Search city, region or zone ID")
                    .desired_width(f32::INFINITY),
            );
            if p.focus {
                r.request_focus();
                p.focus = false;
            }
            if r.changed() {
                p.results = zones::search(&p.query);
                p.selected = None;
                p.error = None;
            }
            egui::ScrollArea::vertical()
                .id_salt("results")
                .max_height(150.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if p.results.is_empty() && !p.query.trim().is_empty() {
                        ui.weak("No matches");
                    }
                    for (i, h) in p.results.iter().enumerate().take(MAX_HITS_SHOWN) {
                        let text = match h.via_alias {
                            Some(a) => format!("{} ({a})", h.display),
                            None => h.display.clone(),
                        };
                        if ui.selectable_label(p.selected == Some(i), text).clicked() {
                            p.selected = Some(i);
                            p.error = None;
                            if !p.label_touched {
                                p.label = h
                                    .via_alias
                                    .map_or_else(|| zones::default_label(h.tz), str::to_owned);
                            }
                        }
                    }
                });
            let l = ui.add(
                egui::TextEdit::singleline(&mut p.label)
                    .hint_text("Label (optional)")
                    .desired_width(f32::INFINITY),
            );
            if l.changed() {
                p.label_touched = true;
                p.error = None;
            }
            if let Some(e) = p.error {
                ui.colored_label(Color32::from_rgb(255, 120, 120), e);
            }
            ui.horizontal(|ui| {
                let sel = p.selected.and_then(|i| p.results.get(i)).map(|h| h.tz);
                if ui
                    .add_enabled(sel.is_some(), egui::Button::new("Add"))
                    .clicked()
                    && let Some(tz) = sel
                {
                    match zones.add(tz, &p.label) {
                        Ok(()) => action = PanelAction::Close,
                        Err(AddError::Duplicate) => {
                            p.error = Some("This zone already has that label.");
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    action = PanelAction::Close;
                }
            });
        });
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        action = PanelAction::Close;
    }
    action
}

#[cfg(feature = "wgpu")]
fn backend_label(cc: &eframe::CreationContext<'_>) -> String {
    match &cc.wgpu_render_state {
        Some(rs) => {
            let i = rs.adapter.get_info();
            format!("wgpu {:?} / {}", i.backend, i.name)
        }
        None => "wgpu (no render state)".into(),
    }
}

#[cfg(not(feature = "wgpu"))]
fn backend_label(_cc: &eframe::CreationContext<'_>) -> String {
    "glow (OpenGL)".into()
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(id) = self.rx.try_recv() {
            match tray::parse(&id) {
                Some(cmd) => self.handle(ctx, cmd),
                None => log_line(&format!("unknown menu id {id}")),
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            log_line(&format!("first frame: {}", win32::diagnostics(self.hwnd)));
        }
        if !self.post_show_logged {
            if self.started.elapsed().as_millis() >= 1000 {
                self.post_show_logged = true;
                log_line(&format!("post-show: {}", win32::diagnostics(self.hwnd)));
            } else {
                // Bounded: stops after the single post-show log line.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        let bg = ui.interact(rect, ui.scope_id().with("bg"), Sense::click_and_drag());
        if bg.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let p = ui.painter();
        p.rect_filled(
            rect,
            12.0,
            Color32::from_black_alpha(opacity_to_alpha(self.opacity)),
        );
        if bg.hovered() {
            p.rect_filled(rect, 12.0, Color32::from_white_alpha(14));
        }

        let mut remove = None;
        let mut add = false;
        bg.context_menu(|ui| {
            if ui.button("Add time zone").clicked() {
                add = true;
                ui.close();
            }
            ui.add_enabled_ui(!self.zones.entries.is_empty(), |ui| {
                ui.menu_button("Remove", |ui| {
                    for (i, z) in self.zones.entries.iter().enumerate() {
                        if ui.button(&z.label).clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    }
                });
            });
            ui.checkbox(&mut self.opts.hour24, "24-hour");
            ui.checkbox(&mut self.opts.seconds, "Seconds");
        });
        if let Some(i) = remove {
            self.zones.remove(i);
        }
        if add {
            self.open_panel();
        }

        let mut size = (CLOCK_W, 0.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(PAD)), |ui| {
            let out = egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .scroll_source(egui::scroll_area::ScrollSource {
                    drag: egui::scroll_area::DragScroll::Never,
                    ..Default::default()
                })
                .show(ui, |ui| self.content_ui(ui));
            size = (out.inner, out.content_size.y);
        });
        let max_h = ctx
            .input(|i| i.viewport().monitor_size)
            .map_or(800.0, |m| m.y - 60.0);
        let want = Vec2::new(size.0 + 2.0 * PAD.x, (size.1 + 2.0 * PAD.y).min(max_h));
        if want != self.last_size {
            self.last_size = want;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            ctx.request_repaint();
        }
    }
}

fn native_options() -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([EMPTY_W + 2.0 * PAD.x, 60.0])
        .with_transparent(true)
        .with_decorations(false)
        .with_taskbar(false)
        .with_resizable(false);
    #[cfg(feature = "wgpu")]
    {
        use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, wgpu};
        let mut wgpu_options = WgpuConfiguration::default();
        if let WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
        eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Wgpu,
            wgpu_options,
            ..Default::default()
        }
    }
    #[cfg(not(feature = "wgpu"))]
    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}

fn main() {
    let res = eframe::run_native(
        "SkyDial",
        native_options(),
        Box::new(|cc| {
            let app = App::new(cc).inspect_err(|e| log_line(&format!("startup failed: {e}")))?;
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = res {
        log_line(&format!("eframe error: {e}"));
    }
    log_line("exit");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_mapping() {
        assert_eq!(opacity_to_alpha(0), 1);
        assert_eq!(opacity_to_alpha(35), 89);
        assert_eq!(opacity_to_alpha(100), 255);
        assert_eq!(opacity_to_alpha(200), 255);
        assert!((0..100).all(|p| opacity_to_alpha(p) <= opacity_to_alpha(p + 1)));
    }
}
