#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aliases;
mod clock;
mod placement;
mod settings;
mod tray;
mod win32;
mod zones;

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use chrono::Utc;
use eframe::egui::{self, Color32, FontId, Sense, Vec2};
use placement::Rect;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use settings::{Settings, TextColor, WindowSettings};
use tray::Cmd;
use win32::Hwnd;
use zones::{AddError, Hit, ZoneList};

/// Appends an error/warning line to `skydial.log` next to the exe (and stderr). Errors are ignored.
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
        .open(exe.with_file_name("skydial.log"))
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
    s: WindowSettings,
    /// Last state written (or loaded); a difference means a save is due.
    saved: Settings,
    /// False until the first frame has finished initial placement.
    settled: bool,
    path: Option<PathBuf>,
    visible: bool,
    reapply_pin: bool,
    zones: ZoneList,
    panel: Option<AddPanel>,
    last_size: Vec2,
    /// Last outer window size in physical pixels, to detect resizes and DPI changes.
    last_px: (i32, i32),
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
        settings: Settings,
        path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let hwnd: Hwnd = match cc.window_handle().map_err(|e| e.to_string())?.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            other => return Err(format!("unexpected window handle {other:?}")),
        };
        let s = settings.window.clone();
        let ctx = cc.egui_ctx.clone();
        if let Err(e) = win32::init_window(hwnd, Box::new(move || ctx.request_repaint())) {
            log_line(&format!("init_window failed: {e}"));
        }
        if let Err(e) = win32::set_pin_mode(hwnd, s.pin_mode) {
            log_line(&format!("set_pin_mode failed: {e}"));
        }
        // Panel and menus assume light text on a dark surface whatever the system theme.
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let (tray, rx) = tray::Tray::new(cc.egui_ctx.clone(), &s)?;
        let mut app = App {
            hwnd,
            tray,
            rx,
            s,
            saved: settings,
            settled: false,
            path,
            visible: true,
            reapply_pin: false,
            zones: ZoneList::default(),
            panel: None,
            last_size: Vec2::ZERO,
            last_px: (0, 0),
        };
        app.initial_placement();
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
        };
        if !self.settled {
            // Initial placement is not a user change: do not write (or overwrite a bad file).
            self.settled = true;
            self.saved = cur;
            return;
        }
        if cur == self.saved {
            return;
        }
        if let Some(p) = &self.path
            && let Err(e) = settings::save(p, &cur)
        {
            log_line(&format!("saving settings failed: {e}"));
        }
        self.saved = cur;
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
            Cmd::Diagnostics => log_line(&win32::diagnostics(self.hwnd)),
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
        let mut width = CLOCK_W;
        let pal = palette(self.s.text);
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
                clock_row(ui, &v, &pal);
            }
            ui.ctx()
                .request_repaint_after(clock::next_redraw(now, opts));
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

fn clock_row(ui: &mut egui::Ui, v: &clock::ClockView, pal: &Palette) {
    ui.horizontal(|ui| {
        shadow_text(ui, &v.label, 15.0, pal.main, pal.shadow);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            shadow_text(ui, &v.time, 20.0, pal.main, pal.shadow);
        });
    });
    ui.horizontal(|ui| {
        shadow_text(
            ui,
            &format!("{}  |  {}", v.date, v.offset),
            11.0,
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
                shadow_text(ui, m, 11.0, pal.marker, pal.shadow);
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

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.reapply_pin) {
            self.reapply_pin_mode();
        }
        let ctx = ui.ctx().clone();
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

        let mut remove = None;
        let mut add = false;
        let (lock0, text0) = (self.s.locked, self.s.text);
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
            ui.checkbox(&mut self.s.hour24, "24-hour");
            ui.checkbox(&mut self.s.seconds, "Seconds");
            ui.checkbox(&mut self.s.locked, "Lock position");
            ui.separator();
            ui.radio_value(&mut self.s.text, TextColor::Light, "Light text");
            ui.radio_value(&mut self.s.text, TextColor::Dark, "Dark text");
        });
        if self.s.locked != lock0 {
            self.tray.sync_lock(self.s.locked);
        }
        if self.s.text != text0 {
            self.tray.sync_text(self.s.text);
        }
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
        // Height cap: the current monitor's work area, converted to points.
        let max_h = win32::window_rect(self.hwnd)
            .and_then(win32::work_area_nearest)
            .map_or(800.0, |w| w.height() as f32 / ctx.pixels_per_point() - 20.0);
        let want = Vec2::new(size.0 + 2.0 * PAD.x, (size.1 + 2.0 * PAD.y).min(max_h));
        if want != self.last_size {
            self.last_size = want;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            ctx.request_repaint();
        }
        self.persist();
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
    let path = settings::default_path();
    let settings = match &path {
        Some(p) => match settings::load(p) {
            settings::Loaded::Ok(s) => s,
            settings::Loaded::Missing => Settings::default(),
            settings::Loaded::Bad(e) => {
                log_line(&format!("settings file unusable, using defaults: {e}"));
                Settings::default()
            }
        },
        None => {
            log_line("APPDATA not set; settings will not be saved");
            Settings::default()
        }
    };
    let opts = native_options(&settings.window);
    let res = eframe::run_native(
        "SkyDial",
        opts,
        Box::new(move |cc| {
            let app = App::new(cc, settings, path)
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
