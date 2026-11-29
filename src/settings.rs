//! Persistent settings (pure: no UI, no Win32). TOML at `%APPDATA%\SkyDial\settings.toml`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PinMode {
    #[default]
    Desktop,
    OnTop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TextColor {
    #[default]
    Light,
    Dark,
}

// Unknown values fall back to the default instead of failing the whole file.
impl<'de> Deserialize<'de> for PinMode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "ontop" => PinMode::OnTop,
            _ => PinMode::Desktop,
        })
    }
}

impl<'de> Deserialize<'de> for TextColor {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "dark" => TextColor::Dark,
            _ => TextColor::Light,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    /// Physical pixels, top-left of the window. `None` until first saved.
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub pin_mode: PinMode,
    pub locked: bool,
    pub click_through: bool,
    pub opacity: u8,
    pub text: TextColor,
    pub hour24: bool,
    pub seconds: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        WindowSettings {
            x: None,
            y: None,
            pin_mode: PinMode::Desktop,
            locked: false,
            click_through: false,
            opacity: 35,
            text: TextColor::Light,
            hour24: true,
            seconds: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub window: WindowSettings,
}

impl Settings {
    pub fn from_toml(s: &str) -> Result<Settings, toml::de::Error> {
        let mut v: Settings = toml::from_str(s)?;
        v.window.opacity = v.window.opacity.min(100);
        Ok(v)
    }

    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}

/// `%APPDATA%\SkyDial\settings.toml`, if `APPDATA` is set.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("SkyDial").join("settings.toml"))
}

pub enum Loaded {
    Ok(Settings),
    /// No file yet: defaults.
    Missing,
    /// Unreadable or invalid: defaults, with the reason. The file is left untouched.
    Bad(String),
}

pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(s) => match Settings::from_toml(&s) {
            Ok(v) => Loaded::Ok(v),
            Err(e) => Loaded::Bad(e.to_string()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::Missing,
        Err(e) => Loaded::Bad(e.to_string()),
    }
}

/// Writes a temp file next to `path`, then renames it over the real file
/// (`std::fs::rename` replaces an existing file on Windows).
pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    let text = s.to_toml().map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("toml.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.window.x = Some(-1200);
        s.window.y = Some(40);
        s.window.pin_mode = PinMode::OnTop;
        s.window.locked = true;
        s.window.click_through = true;
        s.window.opacity = 0;
        s.window.text = TextColor::Dark;
        s.window.hour24 = false;
        s.window.seconds = true;
        let t = s.to_toml().unwrap();
        assert_eq!(Settings::from_toml(&t).unwrap(), s);
    }

    #[test]
    fn missing_fields_take_defaults() {
        assert_eq!(Settings::from_toml("").unwrap(), Settings::default());
        let s = Settings::from_toml("[window]\nx = 5\n").unwrap();
        assert_eq!(s.window.x, Some(5));
        assert_eq!(s.window.opacity, 35);
        assert_eq!(s.window.pin_mode, PinMode::Desktop);
        assert!(s.window.hour24);
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(Settings::from_toml("[window\nx = ").is_err());
        assert!(Settings::from_toml("[window]\nx = \"left\"\n").is_err());
    }

    #[test]
    fn unknown_enum_values_fall_back() {
        let s =
            Settings::from_toml("[window]\npin_mode = \"sideways\"\ntext = \"neon\"\n").unwrap();
        assert_eq!(s.window.pin_mode, PinMode::Desktop);
        assert_eq!(s.window.text, TextColor::Light);
    }

    #[test]
    fn opacity_is_capped() {
        let s = Settings::from_toml("[window]\nopacity = 250\n").unwrap();
        assert_eq!(s.window.opacity, 100);
    }

    #[test]
    fn save_replaces_and_load_reads() {
        let dir = std::env::temp_dir().join(format!("skydial-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        assert!(matches!(load(&path), Loaded::Missing));
        let mut s = Settings::default();
        save(&path, &s).unwrap();
        s.window.opacity = 80;
        save(&path, &s).unwrap();
        assert!(matches!(load(&path), Loaded::Ok(v) if v == s));
        std::fs::write(&path, "not [ toml").unwrap();
        assert!(matches!(load(&path), Loaded::Bad(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
