#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aliases;
mod autostart;
mod clock;
mod placement;
mod settings;
mod tray;
mod win32;
mod zones;

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use chrono::Utc;
use eframe::egui::{self, Color32, FontId, Sense, Vec2};
use placement::Rect;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use settings::{
    Persister, Settings, TEXT_SIZE_DEFAULT, TEXT_SIZE_MAX, TEXT_SIZE_MIN, TextColor, WindowSettings,
};
use tray::Cmd;
use win32::Hwnd;
use zones::{AddError, Hit, RenameError, ZoneList};

/// The log file in the `SkyDial` folder of `%APPDATA%`, if `APPDATA` is set.
fn log_path() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("SkyDial");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("skydial.log"))
}

/// Appends an error/warning line to the log (and stderr). Errors are ignored.
pub fn log_line(msg: &str) {
    eprintln!("{msg}");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let Some(path) = log_path() else {
        return;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

/// True when started with `--diag`: extra layout/window diagnostics go to the log.
fn diag_enabled() -> bool {
    static DIAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DIAG.get_or_init(|| std::env::args().any(|a| a == "--diag"))
}

const DIAG_WINDOW: Duration = Duration::from_secs(10);
const DIAG_FRAMES: u32 = 5;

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

/// State of the settings window (the zone list editor and its add panel).
#[derive(Default)]
struct SettingsUi {
    /// Row being renamed and its text so far; committed on Enter or focus loss.
    editing: Option<(usize, String)>,
    /// Row whose last rename was refused as a duplicate.
    refused: Option<usize>,
    panel: Option<AddPanel>,
}

/// egui's default fonts with Segoe UI (from `%WINDIR%\Fonts`) first in the proportional family.
/// None, with a log line, when the file can't be read: egui's own font is used then.
fn segoe_fonts() -> Option<egui::FontDefinitions> {
    let Some(windir) = std::env::var_os("WINDIR") else {
        log_line("warning: WINDIR is not set; using the default font");
        return None;
    };
    let path = PathBuf::from(windir).join("Fonts").join("segoeui.ttf");
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            log_line(&format!(
                "warning: {} not loaded ({e}); using the default font",
                path.display()
            ));
            return None;
        }
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "segoeui".to_owned(),
        std::sync::Arc::new(egui::FontData::from_owned(data)),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "segoeui".to_owned());
    Some(fonts)
}

fn settings_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("skydial.settings")
}

struct App {
    hwnd: Hwnd,
    tray: tray::Tray,
    rx: Receiver<String>,
    s: WindowSettings,
    /// Decides when a save is due (never for load results alone).
    persister: Persister,
    /// Set when the user moved the window (or a display change pulled it back): only then is a
    /// position-only difference worth saving. Automatic placement and resize clamps are not.
    user_moved: bool,
    path: Option<PathBuf>,
    /// Load problems shown in the banner until dismissed.
    notices: Vec<String>,
    settings_open: bool,
    sui: SettingsUi,
    visible: bool,
    reapply_pin: bool,
    /// Start with Windows, as last read from or written to the registry.
    autostart: bool,
    zones: ZoneList,
    panel: Option<AddPanel>,
    last_size: Vec2,
    /// Last outer window size in physical pixels, to detect resizes and DPI changes.
    last_px: (i32, i32),
    /// `--diag` state (inert otherwise).
    diag: Diag,
}

#[derive(Default)]
struct Diag {
    start: Option<Instant>,
    frames: u32,
    /// Window and client geometry at the last diag line, to log resizes.
    last: Option<String>,
    /// Result of `init_window` (includes the corner-preference call).
    init: String,
}

/// Colours for one text choice. Everything is fully opaque.
struct Palette {
    main: Color32,
    dim: Color32,
    shadow: Color32,
    marker: Color32,
}

fn palette(t: TextColor) -> Palette {
    match t {
        TextColor::Light => Palette {
            main: Color32::WHITE,
            dim: Color32::from_gray(210),
            shadow: Color32::from_rgb(20, 20, 20),
            marker: Color32::from_rgb(255, 190, 80),
        },
        TextColor::Dark => Palette {
            main: Color32::from_rgb(16, 16, 20),
            dim: Color32::from_gray(45),
            shadow: Color32::from_rgb(235, 235, 235),
            marker: Color32::from_rgb(140, 60, 0),
        },
    }
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        startup: settings::Startup,
        path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let settings::Startup { settings, notices } = startup;
        let hwnd: Hwnd = match cc.window_handle().map_err(|e| e.to_string())?.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            other => return Err(format!("unexpected window handle {other:?}")),
        };
        let s = settings.window.clone();
        let ctx = cc.egui_ctx.clone();
        let mut diag = Diag::default();
        match win32::init_window(hwnd, Box::new(move || ctx.request_repaint())) {
            Ok(m) => diag.init = m,
            Err(e) => {
                diag.init = format!("init_window failed: {e}");
                log_line(&diag.init);
            }
        }
        if let Err(e) = win32::set_pin_mode(hwnd, s.pin_mode) {
            log_line(&format!("set_pin_mode failed: {e}"));
        }
        // Panel and menus assume light text on a dark surface whatever the system theme.
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        if let Some(f) = segoe_fonts() {
            cc.egui_ctx.set_fonts(f);
        }
        let autostart = autostart::is_enabled();
        let (tray, rx) = tray::Tray::new(cc.egui_ctx.clone(), &s, autostart)?;
        let mut app = App {
            hwnd,
            tray,
            rx,
            s,
            persister: Persister::default(),
            user_moved: false,
            path,
            notices,
            settings_open: false,
            sui: SettingsUi::default(),
            visible: true,
            reapply_pin: false,
            autostart,
            zones: ZoneList {
                entries: settings.zones,
            },
            panel: None,
            last_size: Vec2::ZERO,
            last_px: (0, 0),
            diag,
        };
        app.initial_placement();
        if diag_enabled() {
            app.diag.start = Some(Instant::now());
            log_line(&format!(
                "diag startup: windows={} args={:?} ppp={} {} | {}",
                win32::os_version(),
                std::env::args().collect::<Vec<_>>(),
                cc.egui_ctx.pixels_per_point(),
                win32::diag_window(hwnd),
                app.diag.init
            ));
            match &cc.gl {
                Some(gl) => log_line(&format!("diag startup: {}", win32::gl_info(gl))),
                None => log_line("diag startup: no GL context"),
            }
        }
        Ok(app)
    }

    fn set_pos(&mut self, r: Rect) {
        self.s.x = Some(r.left);
        self.s.y = Some(r.top);
    }

    fn move_to(&mut self, r: Rect) {
        if let Err(e) = win32::move_window(self.hwnd, r.left, r.top) {
            log_line(&format!("move_window failed: {e}"));
        }
        self.set_pos(r);
    }

    /// Saved position (kept if usable, else moved onto the nearest work area) or, on first run,
    /// the top-right of the primary work area. All in physical pixels.
    fn initial_placement(&mut self) {
        let Some(cur) = win32::window_rect(self.hwnd) else {
            return;
        };
        let (w, h) = (cur.width(), cur.height());
        self.last_px = (w, h);
        let target = match (self.s.x, self.s.y) {
            (Some(x), Some(y)) => {
                let saved = Rect::new(x, y, x + w, y + h);
                win32::work_area_nearest(saved).map(|work| placement::restore(saved, work))
            }
            _ => win32::primary_work_area().map(|work| {
                let margin = (16 * win32::window_dpi(self.hwnd) / 96) as i32;
                placement::top_right(work, w, h, margin)
            }),
        };
        if let Some(t) = target {
            self.move_to(t);
        }
    }

    /// Moves the window fully into its monitor's work area (it grows upward near the bottom).
    fn clamp_to_work(&mut self) {
        self.user_moved = true;
        let Some(r) = win32::window_rect(self.hwnd) else {
            return;
        };
        let Some(work) = win32::work_area_nearest(r) else {
            return;
        };
        let n = placement::clamp_into(r, work);
        if n != r {
            self.move_to(n);
        }
    }

    /// After a resize: pull back only the overflow the growth caused (see placement).
    fn clamp_after_resize(&mut self, old_px: (i32, i32)) {
        let Some(new) = win32::window_rect(self.hwnd) else {
            return;
        };
        let old = Rect::new(new.left, new.top, new.left + old_px.0, new.top + old_px.1);
        let Some(work) = win32::work_area_nearest(new) else {
            return;
        };
        let n = placement::clamp_after_resize(old, new, work);
        if n != new {
            self.move_to(n);
        }
    }

    /// After a drag: remember the position, pulling it back if it ended up unusable.
    fn drag_ended(&mut self) {
        self.user_moved = true;
        let Some(r) = win32::window_rect(self.hwnd) else {
            return;
        };
        self.last_px = (r.width(), r.height());
        let n = match win32::work_area_nearest(r) {
            Some(work) => placement::restore(r, work),
            None => r,
        };
        self.move_to(n);
    }

    fn reapply_pin_mode(&self) {
        if let Err(e) = win32::set_pin_mode(self.hwnd, self.s.pin_mode) {
            log_line(&format!("set_pin_mode failed: {e}"));
        }
    }

    fn persist(&mut self) {
        let cur = Settings {
            window: self.s.clone(),
            zones: self.zones.entries.clone(),
        };
        let moved = std::mem::take(&mut self.user_moved);
        if !self.persister.due(&cur, moved) {
            return;
        }
        if let Some(p) = &self.path
            && let Err(e) = settings::save(p, &cur)
        {
            log_line(&format!("saving settings failed: {e}"));
        }
    }

    /// Opens the settings window, or focuses it if it is already open. Works while the widget
    /// is hidden: eframe then runs no ui pass unless asked, and the window is created by one.
    fn open_settings(&mut self, ctx: &egui::Context) {
        if self.settings_open {
            let id = settings_viewport_id();
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        } else {
            self.settings_open = true;
        }
        if !self.visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        }
        ctx.request_repaint();
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
        self.sui = SettingsUi::default();
    }

    /// Runs the settings window (an immediate viewport, so it edits the live state directly).
    fn show_settings(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        // Explicitly opaque and decorated: child viewports inherit the root's transparency.
        let builder = egui::ViewportBuilder::default()
            .with_title("SkyDial Settings")
            .with_inner_size([420.0, 520.0])
            .with_min_inner_size([360.0, 300.0])
            .with_decorations(true)
            .with_resizable(true)
            .with_transparent(false)
            .with_taskbar(true);
        let text0 = self.s.text;
        let mut close = false;
        ctx.show_viewport_immediate(settings_viewport_id(), builder, |ui, _class| {
            close = ui.input(|i| i.viewport().close_requested());
            self.settings_ui(ui);
        });
        if self.s.text != text0 {
            self.tray.sync_text(self.s.text);
        }
        if close {
            self.close_settings();
            ctx.request_repaint();
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Time zones");
                self.zones_section(ui);
                ui.add_space(8.0);
                ui.separator();
                ui.heading("General");
                let mut on = self.autostart;
                if ui.checkbox(&mut on, "Start with Windows").changed() {
                    self.set_autostart(on);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.heading("Display");
                ui.checkbox(&mut self.s.hour24, "24-hour");
                ui.checkbox(&mut self.s.seconds, "Seconds");
                ui.horizontal(|ui| {
                    ui.label("Opacity");
                    ui.add(egui::Slider::new(&mut self.s.opacity, 0..=100).suffix("%"));
                });
                ui.horizontal(|ui| {
                    ui.label("Text colour");
                    ui.radio_value(&mut self.s.text, TextColor::Light, "Light");
                    ui.radio_value(&mut self.s.text, TextColor::Dark, "Dark");
                });
                ui.horizontal(|ui| {
                    ui.label("Text size");
                    ui.add(
                        egui::Slider::new(&mut self.s.text_size, TEXT_SIZE_MIN..=TEXT_SIZE_MAX)
                            .suffix(" pt"),
                    );
                });
            });
        });
    }

    fn zones_section(&mut self, ui: &mut egui::Ui) {
        if let Some(p) = &mut self.sui.panel {
            if let PanelAction::Close = panel_ui(ui, p, &mut self.zones) {
                self.sui.panel = None;
            }
            return;
        }
        if ui.button("Add time zone").clicked() {
            self.sui.panel = Some(AddPanel::new());
        }
        if self.zones.entries.is_empty() {
            ui.weak("No time zones yet.");
        }
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let (mut remove, mut up, mut down) = (None, None, None);
        let n = self.zones.entries.len();
        for i in 0..n {
            let Some(z) = self.zones.entries.get(i) else {
                break;
            };
            let (shown, id) = (z.label.clone(), z.tz.name());
            ui.horizontal(|ui| {
                let mut text = match &self.sui.editing {
                    Some((j, buf)) if *j == i => buf.clone(),
                    _ => shown,
                };
                let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0));
                if r.changed() || r.gained_focus() {
                    self.sui.editing = Some((i, text));
                    self.sui.refused = None;
                } else if r.lost_focus()
                    && let Some((j, buf)) = self.sui.editing.take()
                    && j == i
                    && !esc
                {
                    // A blank label keeps the previous one (nothing changes).
                    if self.zones.rename(i, &buf) == Err(RenameError::Duplicate) {
                        self.sui.refused = Some(i);
                    }
                }
                if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                    up = Some(i);
                }
                if ui
                    .add_enabled(i + 1 < n, egui::Button::new("Down"))
                    .clicked()
                {
                    down = Some(i);
                }
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
            });
            ui.weak(id);
            if self.sui.refused == Some(i) {
                ui.colored_label(
                    Color32::from_rgb(255, 120, 120),
                    "This zone already has that label.",
                );
            }
            ui.add_space(4.0);
        }
        let changed = if let Some(i) = remove {
            self.zones.remove(i);
            true
        } else if let Some(i) = up {
            self.zones.move_up(i)
        } else if let Some(i) = down {
            self.zones.move_down(i)
        } else {
            false
        };
        if changed {
            self.sui.editing = None;
            self.sui.refused = None;
        }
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

    /// Writes the Run entry, then re-reads the registry so the tray check mark and the Settings
    /// checkbox show what is really stored (also when the write failed).
    fn set_autostart(&mut self, on: bool) {
        if let Err(e) = autostart::set(on) {
            log_line(&format!("start with Windows failed: {e}"));
        }
        self.autostart = autostart::is_enabled();
        self.tray.sync_startup(self.autostart);
    }

    /// Native context menu at the cursor.
    fn show_context_menu(&mut self, ctx: &egui::Context) {
        let labels: Vec<String> = self.zones.entries.iter().map(|z| z.label.clone()).collect();
        match tray::context_menu(&self.s, &labels) {
            Ok(m) => {
                win32::show_context_menu(self.hwnd, &m);
                // Showing the menu takes the foreground; restore the pinned position.
                self.reapply_pin = true;
                ctx.request_repaint();
            }
            Err(e) => log_line(&format!("context menu failed: {e}")),
        }
    }

    fn set_visible(&mut self, ctx: &egui::Context, v: bool) {
        self.visible = v;
        // Goes through winit so its visible flag stays in sync; pin is re-applied next frame.
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(v));
        self.reapply_pin = true;
        ctx.request_repaint();
    }

    fn handle(&mut self, ctx: &egui::Context, cmd: Cmd) {
        match cmd {
            Cmd::ShowHide => self.set_visible(ctx, !self.visible),
            Cmd::AddZone => {
                self.set_visible(ctx, true);
                self.open_panel();
            }
            Cmd::Pin(m) => {
                self.s.pin_mode = m;
                if let Err(e) = win32::set_pin_mode(self.hwnd, m) {
                    log_line(&format!("set_pin_mode failed: {e}"));
                    self.s.pin_mode = win32::current_mode();
                }
                self.tray.sync_pin(self.s.pin_mode);
            }
            Cmd::Lock => self.s.locked = self.tray.lock_checked(),
            Cmd::ToggleLock => {
                self.s.locked = !self.s.locked;
                self.tray.sync_lock(self.s.locked);
            }
            Cmd::Hour24 => self.s.hour24 = !self.s.hour24,
            Cmd::Seconds => self.s.seconds = !self.s.seconds,
            Cmd::Remove(i) => self.zones.remove(i),
            Cmd::Text(c) => {
                self.s.text = c;
                self.tray.sync_text(c);
            }
            Cmd::Opacity(p) => self.s.opacity = p,
            Cmd::ClickThrough => {
                let on = self.tray.click_through_checked();
                self.s.click_through = on;
                // winit keeps its own WS_EX_TRANSPARENT/LAYERED state in sync this way.
                ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(on));
            }
            Cmd::Settings => self.open_settings(ctx),
            Cmd::Startup => {
                let on = self.tray.startup_checked();
                self.set_autostart(on);
            }
            Cmd::Exit => {
                self.persist();
                // Make sure a hidden window still processes the close request.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Lays out the widget content and returns the window content width.
    fn content_ui(&mut self, ui: &mut egui::Ui) -> f32 {
        let mut close_panel = false;
        let mut open_panel = false;
        let scale = f32::from(self.s.text_size) / f32::from(TEXT_SIZE_DEFAULT);
        let mut width = CLOCK_W * scale;
        let pal = palette(self.s.text);
        let mut dismiss = false;
        if !self.notices.is_empty() {
            dismiss = notice_banner(ui, &self.notices);
        }
        if let Some(p) = &mut self.panel {
            width = PANEL_W;
            match panel_ui(ui, p, &mut self.zones) {
                PanelAction::Close => close_panel = true,
                PanelAction::None => {}
            }
        } else if self.zones.entries.is_empty() {
            width = EMPTY_W;
            // Opaque at every background opacity.
            let b = egui::Button::new(egui::RichText::new("Add time zone").color(Color32::WHITE))
                .fill(Color32::from_rgb(40, 70, 120));
            open_panel = ui.add(b).clicked();
        } else {
            let now = Utc::now();
            let local = chrono::Local;
            let opts = clock::ClockOpts {
                hour24: self.s.hour24,
                seconds: self.s.seconds,
            };
            for z in &self.zones.entries {
                let v = clock::view(z.tz, &z.label, now, &local, opts);
                clock_row(ui, &v, &pal, scale);
            }
            ui.ctx()
                .request_repaint_after(clock::next_redraw(now, opts));
        }
        if dismiss {
            self.notices.clear();
        }
        if close_panel {
            self.close_panel();
        }
        if open_panel {
            self.open_panel();
        }
        if !self.notices.is_empty() {
            width = width.max(CLOCK_W);
        }
        width
    }
}

enum PanelAction {
    None,
    Close,
}

fn shadow_text(ui: &mut egui::Ui, s: &str, size: f32, color: Color32, shadow: Color32) {
    let font = FontId::proportional(size);
    let p = ui.painter();
    let shadow = p.layout_no_wrap(s.to_owned(), font.clone(), shadow);
    let main = p.layout_no_wrap(s.to_owned(), font, color);
    let (rect, _) = ui.allocate_exact_size(main.size(), Sense::hover());
    let p = ui.painter();
    p.galley(rect.min + Vec2::splat(1.0), shadow, Color32::BLACK);
    p.galley(rect.min, main, Color32::WHITE);
}

/// Dismissable notice banner (opaque, so readable at 0% opacity). True when x was clicked.
fn notice_banner(ui: &mut egui::Ui, notices: &[String]) -> bool {
    let mut dismiss = false;
    egui::Frame::new()
        .fill(Color32::from_rgb(90, 50, 20))
        .corner_radius(6.0)
        .inner_margin(6.0)
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                dismiss = ui.button("x").clicked();
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    for n in notices {
                        ui.label(egui::RichText::new(n).color(Color32::WHITE).size(11.0));
                    }
                });
            });
        });
    ui.add_space(6.0);
    dismiss
}

fn clock_row(ui: &mut egui::Ui, v: &clock::ClockView, pal: &Palette, scale: f32) {
    ui.horizontal(|ui| {
        shadow_text(ui, &v.label, 15.0 * scale, pal.main, pal.shadow);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            shadow_text(ui, &v.time, 20.0 * scale, pal.main, pal.shadow);
        });
    });
    ui.horizontal(|ui| {
        shadow_text(
            ui,
            &format!("{}  |  {}", v.date, v.offset),
            11.0 * scale,
            pal.dim,
            pal.shadow,
        );
        let marker = match v.day {
            clock::Day::Same => None,
            clock::Day::Yesterday => Some("Yesterday"),
            clock::Day::Tomorrow => Some("Tomorrow"),
        };
        if let Some(m) = marker {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                shadow_text(ui, m, 11.0 * scale, pal.marker, pal.shadow);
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

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(id) = self.rx.try_recv() {
            match tray::parse(&id) {
                Some(cmd) => self.handle(ctx, cmd),
                None => log_line(&format!("unknown menu id {id}")),
            }
        }
        let ev = win32::take_events();
        if ev & win32::EVT_MOVED != 0 {
            self.drag_ended();
        }
        if ev & win32::EVT_DISPLAY != 0 {
            self.clamp_to_work();
        }
        if ev & win32::EVT_CONTEXT != 0 {
            self.show_context_menu(ctx);
        }
        if ev & win32::EVT_SHOW != 0 {
            self.set_visible(ctx, true);
        }
        if ev & win32::EVT_RESUME != 0 {
            // Z order can be lost over sleep; make sure the clocks are redrawn at once.
            self.reapply_pin_mode();
        }
        if ev != 0 {
            // Clocks recompute from the current time and local zone on every redraw.
            ctx.request_repaint();
        }
        // ui() does not run while the window is hidden; keep tray changes saved.
        self.persist();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let diag_rect = diag_enabled().then(|| ui.max_rect());
        if std::mem::take(&mut self.reapply_pin) {
            self.reapply_pin_mode();
        }
        let ctx = ui.ctx().clone();
        // First, so the widget below already shows what Settings just changed.
        self.show_settings(&ctx);
        // A resize or DPI change: keep the window inside its monitor (not mid-drag).
        if !win32::moving()
            && let Some(r) = win32::window_rect(self.hwnd)
            && (r.width(), r.height()) != self.last_px
        {
            let old_px = std::mem::replace(&mut self.last_px, (r.width(), r.height()));
            self.clamp_after_resize(old_px);
        }

        let rect = ui.max_rect();
        let bg = ui.interact(rect, ui.scope_id().with("bg"), Sense::click_and_drag());
        if !self.s.locked && bg.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let p = ui.painter();
        p.rect_filled(
            rect,
            12.0,
            Color32::from_black_alpha(opacity_to_alpha(self.s.opacity)),
        );
        if bg.hovered() {
            p.rect_filled(rect, 12.0, Color32::from_white_alpha(14));
        }

        let mut size = (
            CLOCK_W * f32::from(self.s.text_size) / f32::from(TEXT_SIZE_DEFAULT),
            0.0,
        );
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
        // Size cap: the current monitor's work area, converted to points.
        let ppp = ctx.pixels_per_point();
        let (max_w, max_h) = win32::window_rect(self.hwnd)
            .and_then(win32::work_area_nearest)
            .map_or((1200.0, 800.0), |w| {
                (w.width() as f32 / ppp, w.height() as f32 / ppp - 20.0)
            });
        let want = Vec2::new(
            (size.0 + 2.0 * PAD.x).min(max_w),
            (size.1 + 2.0 * PAD.y).min(max_h),
        );
        if want != self.last_size {
            self.last_size = want;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            ctx.request_repaint();
        }
        self.persist();
        if let Some(max_rect) = diag_rect {
            self.diag_frame(&ctx, frame, max_rect);
        }
    }
}

impl App {
    /// `--diag`: logs the first frames and every geometry change in the first 10 s.
    fn diag_frame(&mut self, ctx: &egui::Context, frame: &eframe::Frame, max_rect: egui::Rect) {
        let Some(start) = self.diag.start else {
            return;
        };
        if start.elapsed() > DIAG_WINDOW {
            return;
        }
        let win = win32::diag_window(self.hwnd);
        let key = format!("{win} {max_rect:?}");
        let first = self.diag.frames < DIAG_FRAMES;
        let resized = self.diag.last.as_deref().is_some_and(|l| l != key);
        if first || resized {
            let gl = frame
                .gl()
                .map_or_else(|| "no GL".to_owned(), |gl| win32::gl_info(gl));
            log_line(&format!(
                "diag frame={} t={}ms{} ppp={} screen_rect={:?} max_rect={:?} requested_inner={:?} {} | {}",
                self.diag.frames,
                start.elapsed().as_millis(),
                if resized { " RESIZE" } else { "" },
                ctx.pixels_per_point(),
                ctx.content_rect(),
                max_rect,
                self.last_size,
                win,
                gl
            ));
        }
        self.diag.last = Some(key);
        self.diag.frames += 1;
        // Make sure the first frames happen even when idle; stops after DIAG_FRAMES.
        if self.diag.frames < DIAG_FRAMES {
            ctx.request_repaint();
        }
    }
}

fn native_options(s: &WindowSettings) -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([EMPTY_W + 2.0 * PAD.x, 60.0])
        .with_transparent(true)
        .with_decorations(false)
        .with_taskbar(false)
        .with_resizable(false)
        .with_mouse_passthrough(s.click_through);
    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}

fn main() {
    // A second copy asks the running one to show itself and exits.
    if !win32::claim_single_instance() {
        return;
    }
    let path = settings::default_path();
    let startup = match &path {
        Some(p) => {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
            settings::startup(p, &stamp)
        }
        None => {
            log_line("APPDATA not set; settings will not be saved");
            settings::Startup {
                settings: Settings::default(),
                notices: Vec::new(),
            }
        }
    };
    for n in &startup.notices {
        log_line(n);
    }
    let opts = native_options(&startup.settings.window);
    let res = eframe::run_native(
        "SkyDial",
        opts,
        Box::new(move |cc| {
            let app = App::new(cc, startup, path)
                .inspect_err(|e| log_line(&format!("startup failed: {e}")))?;
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = res {
        log_line(&format!("eframe error: {e}"));
    }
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

    #[test]
    fn text_is_opaque() {
        for t in [TextColor::Light, TextColor::Dark] {
            let p = palette(t);
            for c in [p.main, p.dim, p.shadow, p.marker] {
                assert_eq!(c.a(), 255);
            }
        }
    }
}
