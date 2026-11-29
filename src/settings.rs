//! Persistent settings (pure: no UI, no Win32). TOML at `%APPDATA%\SkyDial\settings.toml`.

use std::path::{Path, PathBuf};

use chrono_tz::Tz;
use serde::{Deserialize, Deserializer, Serialize};

use crate::zones::{Zone, default_label};

pub const TEXT_SIZE_MIN: u8 = 10;
pub const TEXT_SIZE_MAX: u8 = 28;
pub const TEXT_SIZE_DEFAULT: u8 = 14;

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
    /// Points, [`TEXT_SIZE_MIN`]..=[`TEXT_SIZE_MAX`].
    pub text_size: u8,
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
            text_size: TEXT_SIZE_DEFAULT,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub window: WindowSettings,
    pub zones: Vec<Zone>,
}

/// On-disk form of one zone: the ID stays a string so a bad one can be skipped, not fatal.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RawZone {
    tz: String,
    label: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FileForm {
    window: WindowSettings,
    zones: Vec<RawZone>,
}

impl Settings {
    /// Parses a settings file. Invalid or duplicate zones are skipped and reported in the
    /// returned warnings; every valid zone is kept, in order.
    pub fn from_toml(s: &str) -> Result<(Settings, Vec<String>), toml::de::Error> {
        let f: FileForm = toml::from_str(s)?;
        let mut window = f.window;
        window.opacity = window.opacity.min(100);
        window.text_size = window.text_size.clamp(TEXT_SIZE_MIN, TEXT_SIZE_MAX);
        let mut zones: Vec<Zone> = Vec::new();
        let mut warnings = Vec::new();
        for r in f.zones {
            let Ok(tz) = r.tz.parse::<Tz>() else {
                warnings.push(format!(
                    "Skipped unknown time zone \"{}\" (label \"{}\")",
                    r.tz, r.label
                ));
                continue;
            };
            let label = match r.label.trim() {
                "" => default_label(tz),
                l => l.to_owned(),
            };
            if zones.iter().any(|z| z.tz == tz && z.label == label) {
                warnings.push(format!(
                    "Skipped duplicate time zone \"{}\" (label \"{label}\")",
                    r.tz
                ));
                continue;
            }
            zones.push(Zone { tz, label });
        }
        Ok((Settings { window, zones }, warnings))
    }

    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        let f = FileForm {
            window: self.window.clone(),
            zones: self
                .zones
                .iter()
                .map(|z| RawZone {
                    tz: z.tz.name().to_owned(),
                    label: z.label.clone(),
                })
                .collect(),
        };
        toml::to_string_pretty(&f)
    }
}

/// Decides when a save is due. The first call only records the baseline (initial placement and
/// load results are not user changes), so a file with bad content is not rewritten until the
/// user actually changes something.
#[derive(Default)]
pub struct Persister {
    saved: Settings,
    settled: bool,
}

impl Persister {
    /// `moved`: the user moved the window. Without it a position-only difference (automatic
    /// placement or a resize clamp, e.g. when a load notice widens the widget) is not a change.
    pub fn due(&mut self, cur: &Settings, moved: bool) -> bool {
        if !self.settled {
            self.settled = true;
            self.saved = cur.clone();
            return false;
        }
        let mut cmp = cur.clone();
        if !moved {
            cmp.window.x = self.saved.window.x;
            cmp.window.y = self.saved.window.y;
        }
        if cmp == self.saved {
            return false;
        }
        self.saved = cur.clone();
        true
    }
}

/// `%APPDATA%\SkyDial\settings.toml`, if `APPDATA` is set.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("SkyDial").join("settings.toml"))
}

/// Settings for this run plus the problems to show the user (also logged).
pub struct Startup {
    pub settings: Settings,
    pub notices: Vec<String>,
}

/// Loads `path`. A missing file gives defaults. A corrupt file is copied to
/// `settings.corrupt-<stamp>.toml` next to it and defaults (no zones) are used; the original is
/// left in place until the next save replaces it. Never fails.
pub fn startup(path: &Path, stamp: &str) -> Startup {
    let bad = |reason: String| {
        let backup = path.with_file_name(format!("settings.corrupt-{stamp}.toml"));
        let note = match std::fs::copy(path, &backup) {
            Ok(_) => format!(
                "Settings file was unreadable ({reason}). A backup was saved to {}. Starting empty.",
                backup.display()
            ),
            Err(e) => format!(
                "Settings file was unreadable ({reason}) and could not be backed up ({e}). Starting empty."
            ),
        };
        Startup {
            settings: Settings::default(),
            notices: vec![note],
        }
    };
    match std::fs::read_to_string(path) {
        Ok(s) => match Settings::from_toml(&s) {
            Ok((settings, notices)) => Startup { settings, notices },
            Err(e) => bad(e.to_string().replace('\n', " ")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Startup {
            settings: Settings::default(),
            notices: Vec::new(),
        },
        Err(e) => bad(e.to_string()),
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
    use chrono_tz::{America, Asia, Europe};

    fn parse(t: &str) -> (Settings, Vec<String>) {
        Settings::from_toml(t).unwrap()
    }

    fn zone(tz: Tz, label: &str) -> Zone {
        Zone {
            tz,
            label: label.to_owned(),
        }
    }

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
        s.window.text_size = 22;
        s.zones = vec![
            zone(Asia::Kolkata, "Hyderabad"),
            zone(Europe::London, "Amma"),
            zone(Asia::Kolkata, "Home"),
            zone(America::New_York, "New York"),
        ];
        let (back, warnings) = parse(&s.to_toml().unwrap());
        assert_eq!(back, s);
        assert!(warnings.is_empty());
    }

    #[test]
    fn m2_file_loads() {
        let m2 = "[window]\nx = 5\ny = 6\npin_mode = \"ontop\"\nlocked = true\nclick_through = false\nopacity = 50\ntext = \"dark\"\nhour24 = false\nseconds = true\n";
        let (s, w) = parse(m2);
        assert!(w.is_empty());
        assert!(s.zones.is_empty());
        assert_eq!(s.window.text_size, TEXT_SIZE_DEFAULT);
        assert_eq!(s.window.opacity, 50);
        assert_eq!(s.window.pin_mode, PinMode::OnTop);
    }

    #[test]
    fn missing_fields_take_defaults() {
        assert_eq!(parse("").0, Settings::default());
        let s = parse("[window]\nx = 5\n").0;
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
        let s = parse("[window]\npin_mode = \"sideways\"\ntext = \"neon\"\n").0;
        assert_eq!(s.window.pin_mode, PinMode::Desktop);
        assert_eq!(s.window.text, TextColor::Light);
    }

    #[test]
    fn opacity_is_capped_and_text_size_clamped() {
        assert_eq!(parse("[window]\nopacity = 250\n").0.window.opacity, 100);
        assert_eq!(parse("[window]\ntext_size = 2\n").0.window.text_size, 10);
        assert_eq!(parse("[window]\ntext_size = 99\n").0.window.text_size, 28);
        assert_eq!(parse("[window]\ntext_size = 20\n").0.window.text_size, 20);
    }

    #[test]
    fn invalid_zone_is_skipped_and_others_kept() {
        let t = "[[zones]]\ntz = \"Asia/Kolkata\"\nlabel = \"Hyderabad\"\n\n\
                 [[zones]]\ntz = \"Mars/Olympus\"\nlabel = \"X\"\n\n\
                 [[zones]]\ntz = \"Europe/London\"\nlabel = \"\"\n";
        let (s, w) = parse(t);
        assert_eq!(
            s.zones,
            vec![
                zone(Asia::Kolkata, "Hyderabad"),
                zone(Europe::London, "London")
            ]
        );
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("\"Mars/Olympus\"") && w[0].contains("label \"X\""));
    }

    #[test]
    fn duplicate_in_file_is_skipped() {
        let t = "[[zones]]\ntz = \"Asia/Kolkata\"\nlabel = \"A\"\n\n\
                 [[zones]]\ntz = \"Asia/Kolkata\"\nlabel = \"B\"\n\n\
                 [[zones]]\ntz = \"Asia/Kolkata\"\nlabel = \"A\"\n";
        let (s, w) = parse(t);
        assert_eq!(
            s.zones,
            vec![zone(Asia::Kolkata, "A"), zone(Asia::Kolkata, "B")]
        );
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn invalid_zone_does_not_trigger_a_save_until_a_change() {
        let t = "[[zones]]\ntz = \"Mars/Olympus\"\nlabel = \"X\"\n\n\
                 [[zones]]\ntz = \"Asia/Kolkata\"\nlabel = \"H\"\n";
        let (mut s, w) = parse(t);
        assert_eq!(w.len(), 1);
        let mut p = Persister::default();
        assert!(!p.due(&s, false));
        assert!(!p.due(&s, false));
        // Automatic repositioning is not a change; a user move is.
        s.window.x = Some(10);
        assert!(!p.due(&s, false));
        assert!(p.due(&s, true));
        s.zones.push(zone(Europe::London, "L"));
        assert!(p.due(&s, false));
        assert!(!p.due(&s, false));
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skydial-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn corrupt_file_is_backed_up_and_defaults_used() {
        let dir = temp_dir("corrupt");
        let path = dir.join("settings.toml");
        std::fs::write(&path, "not [ toml").unwrap();
        let st = startup(&path, "20260101-120000");
        assert_eq!(st.settings, Settings::default());
        assert!(st.settings.zones.is_empty());
        assert_eq!(st.notices.len(), 1);
        let backup = dir.join("settings.corrupt-20260101-120000.toml");
        assert!(st.notices[0].contains("settings.corrupt-20260101-120000.toml"));
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "not [ toml");
        // Original is untouched until the next save.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not [ toml");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_gives_defaults_without_notice() {
        let dir = temp_dir("missing");
        let st = startup(&dir.join("settings.toml"), "x");
        assert_eq!(st.settings, Settings::default());
        assert!(st.notices.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_replaces_and_startup_reads() {
        let dir = temp_dir("save");
        let path = dir.join("settings.toml");
        let mut s = Settings::default();
        save(&path, &s).unwrap();
        s.window.opacity = 80;
        s.zones.push(zone(Asia::Kolkata, "Hyderabad"));
        save(&path, &s).unwrap();
        let st = startup(&path, "x");
        assert_eq!(st.settings, s);
        assert!(st.notices.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
