//! Tray icon and menu. Menu events are forwarded as id strings over a channel.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::settings::{PinMode, TextColor, WindowSettings};

pub const OPACITY_PRESETS: [u8; 7] = [0, 10, 25, 35, 50, 75, 100];

#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
    ShowHide,
    AddZone,
    Pin(PinMode),
    Lock,
    Text(TextColor),
    Opacity(u8),
    ClickThrough,
    Hour24,
    Seconds,
    ToggleLock,
    Remove(usize),
    Settings,
    Startup,
    Exit,
}

pub fn parse(id: &str) -> Option<Cmd> {
    Some(match id {
        "show_hide" => Cmd::ShowHide,
        "add_zone" => Cmd::AddZone,
        "pin_desktop" => Cmd::Pin(PinMode::Desktop),
        "pin_top" => Cmd::Pin(PinMode::OnTop),
        "lock" => Cmd::Lock,
        "text_light" => Cmd::Text(TextColor::Light),
        "text_dark" => Cmd::Text(TextColor::Dark),
        "click_through" => Cmd::ClickThrough,
        "settings" => Cmd::Settings,
        "startup" => Cmd::Startup,
        "exit" => Cmd::Exit,
        "hour24" => Cmd::Hour24,
        "seconds" => Cmd::Seconds,
        "ctx_lock" => Cmd::ToggleLock,
        _ => {
            if let Some(i) = id.strip_prefix("rm_") {
                Cmd::Remove(i.parse().ok()?)
            } else {
                Cmd::Opacity(id.strip_prefix("op_")?.parse().ok().filter(|p| *p <= 100)?)
            }
        }
    })
}

pub struct Tray {
    _icon: TrayIcon,
    pin: [(PinMode, CheckMenuItem); 2],
    text: [(TextColor, CheckMenuItem); 2],
    lock: CheckMenuItem,
    click_through: CheckMenuItem,
    startup: CheckMenuItem,
}

impl Tray {
    /// Must be called on the main thread (inside eframe's creation closure).
    pub fn new(
        ctx: eframe::egui::Context,
        initial: &WindowSettings,
        startup_on: bool,
    ) -> Result<(Tray, Receiver<String>), String> {
        let (tx, rx) = channel();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = tx.send(e.id.0);
            ctx.request_repaint();
        })));
        // Swallow icon click events so they do not pile up in the default queue.
        TrayIconEvent::set_event_handler(Some(|_| {}));

        let e = |r: Result<(), tray_icon::menu::Error>| r.map_err(|e| e.to_string());
        let show = MenuItem::with_id("show_hide", "Show/Hide", true, None);
        let add = MenuItem::with_id("add_zone", "Add time zone", true, None);
        let pin = [
            (PinMode::Desktop, "pin_desktop", "Desktop"),
            (PinMode::OnTop, "pin_top", "Always on top"),
        ]
        .map(|(m, id, text)| {
            (
                m,
                CheckMenuItem::with_id(id, text, true, m == initial.pin_mode, None),
            )
        });
        let text = [
            (TextColor::Light, "text_light", "Light"),
            (TextColor::Dark, "text_dark", "Dark"),
        ]
        .map(|(c, id, label)| {
            (
                c,
                CheckMenuItem::with_id(id, label, true, c == initial.text, None),
            )
        });
        let text_menu = Submenu::new("Text colour", true);
        for (_, item) in &text {
            e(text_menu.append(item))?;
        }
        let lock = CheckMenuItem::with_id("lock", "Lock position", true, initial.locked, None);
        let pin_menu = Submenu::new("Pin mode", true);
        for (_, item) in &pin {
            e(pin_menu.append(item))?;
        }
        let op_menu = Submenu::new("Opacity", true);
        for p in OPACITY_PRESETS {
            e(op_menu.append(&MenuItem::with_id(
                format!("op_{p}"),
                format!("{p}%"),
                true,
                None,
            )))?;
        }
        let click_through = CheckMenuItem::with_id(
            "click_through",
            "Click-through",
            true,
            initial.click_through,
            None,
        );
        let startup =
            CheckMenuItem::with_id("startup", "Start with Windows", true, startup_on, None);
        let settings = MenuItem::with_id("settings", "Settings\u{2026}", true, None);
        let exit = MenuItem::with_id("exit", "Exit", true, None);
        let menu = Menu::new();
        e(menu.append_items(&[
            &show,
            &add,
            &pin_menu,
            &lock,
            &click_through,
            &op_menu,
            &text_menu,
            &settings,
            &startup,
            &PredefinedMenuItem::separator(),
            &exit,
        ]))?;

        let icon = Icon::from_rgba(dial_rgba(), 32, 32).map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(icon)
            .with_tooltip("SkyDial")
            .build()
            .map_err(|e| e.to_string())?;
        Ok((
            Tray {
                _icon: tray,
                pin,
                text,
                lock,
                click_through,
                startup,
            },
            rx,
        ))
    }

    /// Radio-style check marks for the pin items.
    pub fn sync_pin(&self, mode: PinMode) {
        for (m, item) in &self.pin {
            item.set_checked(*m == mode);
        }
    }

    pub fn sync_text(&self, c: TextColor) {
        for (t, item) in &self.text {
            item.set_checked(*t == c);
        }
    }

    pub fn sync_lock(&self, on: bool) {
        self.lock.set_checked(on);
    }

    pub fn lock_checked(&self) -> bool {
        self.lock.is_checked()
    }

    pub fn sync_startup(&self, on: bool) {
        self.startup.set_checked(on);
    }

    pub fn startup_checked(&self) -> bool {
        self.startup.is_checked()
    }

    pub fn click_through_checked(&self) -> bool {
        self.click_through.is_checked()
    }
}

/// Right-click menu, rebuilt on every open so check marks and the Remove list are current.
pub fn context_menu(s: &WindowSettings, labels: &[String]) -> Result<Menu, String> {
    let e = |r: Result<(), tray_icon::menu::Error>| r.map_err(|e| e.to_string());
    let menu = Menu::new();
    let remove = Submenu::new("Remove", !labels.is_empty());
    for (i, l) in labels.iter().enumerate() {
        e(remove.append(&MenuItem::with_id(format!("rm_{i}"), l, true, None)))?;
    }
    let check = |id: &str, label: &str, on: bool| CheckMenuItem::with_id(id, label, true, on, None);
    e(menu.append_items(&[
        &MenuItem::with_id("add_zone", "Add time zone", true, None),
        &remove,
        &check("hour24", "24-hour", s.hour24),
        &check("seconds", "Seconds", s.seconds),
        &check("ctx_lock", "Lock position", s.locked),
        &PredefinedMenuItem::separator(),
        &check("text_light", "Light text", s.text == TextColor::Light),
        &check("text_dark", "Dark text", s.text == TextColor::Dark),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("settings", "Settings\u{2026}", true, None),
    ]))?;
    Ok(menu)
}

/// 32x32 dial: ring, dark face, two hands.
fn dial_rgba() -> Vec<u8> {
    let mut px = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32i32 {
        for x in 0..32i32 {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let r = (dx * dx + dy * dy).sqrt();
            let hand = (x == 15 || x == 16) && (7..=16).contains(&y)
                || (y == 15 || y == 16) && (15..=22).contains(&x);
            let c: [u8; 4] = if r > 14.5 {
                [0, 0, 0, 0]
            } else if r > 12.0 {
                [235, 240, 250, 255]
            } else if hand {
                [255, 170, 40, 255]
            } else {
                [25, 45, 90, 255]
            };
            px.extend_from_slice(&c);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids() {
        assert_eq!(parse("op_35"), Some(Cmd::Opacity(35)));
        assert_eq!(parse("op_101"), None);
        assert_eq!(parse("op_x"), None);
        assert_eq!(parse("pin_top"), Some(Cmd::Pin(PinMode::OnTop)));
        assert_eq!(parse("add_zone"), Some(Cmd::AddZone));
        assert_eq!(parse("lock"), Some(Cmd::Lock));
        assert_eq!(parse("text_dark"), Some(Cmd::Text(TextColor::Dark)));
        assert_eq!(parse("settings"), Some(Cmd::Settings));
        assert_eq!(parse("startup"), Some(Cmd::Startup));
        assert_eq!(parse("rm_2"), Some(Cmd::Remove(2)));
        assert_eq!(parse("rm_x"), None);
        assert_eq!(parse("hour24"), Some(Cmd::Hour24));
        assert_eq!(parse("diag"), None);
        assert_eq!(parse("pin_workerw"), None);
        assert_eq!(parse("nope"), None);
        assert_eq!(dial_rgba().len(), 32 * 32 * 4);
    }
}
