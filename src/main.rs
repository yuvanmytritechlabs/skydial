#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tray;
mod win32;

use std::io::Write;
use std::sync::mpsc::Receiver;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray::Cmd;
use win32::{Hwnd, PinMode};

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

struct App {
    hwnd: Hwnd,
    tray: tray::Tray,
    rx: Receiver<String>,
    opacity: u8,
    mode: PinMode,
    backend: String,
    visible: bool,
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
        let backend = backend_label(cc);
        log_line(&format!("start: backend={backend}"));
        match win32::init_window(hwnd) {
            Ok(s) => log_line(&s),
            Err(e) => log_line(&format!("init_window failed: {e}")),
        }
        if let Err(e) = win32::set_pin_mode(hwnd, mode) {
            log_line(&format!("set_pin_mode failed: {e}"));
        }
        let (tray, rx) = tray::Tray::new(cc.egui_ctx.clone(), mode)?;
        log_line(&win32::diagnostics(hwnd));
        Ok(App {
            hwnd,
            tray,
            rx,
            opacity: DEFAULT_OPACITY,
            mode,
            backend,
            visible: true,
            first_frame_logged: false,
            started: std::time::Instant::now(),
            post_show_logged: false,
        })
    }

    fn handle(&mut self, ctx: &egui::Context, cmd: Cmd) {
        let res = match cmd {
            Cmd::ShowHide => {
                self.visible = !self.visible;
                win32::show_window(self.hwnd, self.visible)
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
        let rect = ui.max_rect();
        let bg = ui.interact(rect, egui::Id::unique("bg"), Sense::click_and_drag());
        if bg.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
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
        let text = |pos: Pos2, s: &str, size: f32| {
            let font = FontId::proportional(size);
            p.text(
                pos + Vec2::splat(1.0),
                Align2::LEFT_TOP,
                s,
                font.clone(),
                Color32::from_rgb(20, 20, 20),
            );
            p.text(pos, Align2::LEFT_TOP, s, font, Color32::WHITE);
        };
        let o = rect.min + Vec2::new(14.0, 10.0);
        let short: String = self.backend.chars().take(36).collect();
        text(o, "SkyDial M0", 16.0);
        text(o + Vec2::new(0.0, 24.0), &short, 11.0);
        text(
            o + Vec2::new(0.0, 40.0),
            &format!("{} | opacity {}%", self.mode.label(), self.opacity),
            11.0,
        );
        let slider = Rect::from_min_size(
            o + Vec2::new(0.0, 62.0),
            Vec2::new(rect.width() - 28.0, 22.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(slider), |ui| {
            ui.visuals_mut().override_text_color = Some(Color32::WHITE);
            ui.add(egui::Slider::new(&mut self.opacity, 0..=100).suffix("%"));
        });
    }
}

fn native_options() -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([260.0, 120.0])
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
        "SkyDial M0",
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
