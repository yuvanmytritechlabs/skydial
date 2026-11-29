//! Start-with-Windows logic (pure). The registry (win32.rs) is the source of truth.

use std::path::Path;

/// The Run-key value for `exe`: the full path in double quotes.
pub fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// True when the stored Run value launches exactly this exe (case-insensitive, as Windows paths
/// are; quotes optional). A value written for a moved exe does not match.
pub fn matches(stored: &str, exe: &Path) -> bool {
    let stored = stored.trim().trim_matches('"');
    stored.eq_ignore_ascii_case(&exe.display().to_string())
}

/// Current state from the registry, for this exe.
pub fn is_enabled() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    crate::win32::run_value_get().is_some_and(|v| matches(&v, &exe))
}

/// Turns the Run entry on (rewriting it for this exe) or off.
pub fn set(on: bool) -> Result<(), String> {
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        crate::win32::run_value_set(&run_value(&exe))
    } else {
        crate::win32::run_value_delete()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn quotes_path_with_spaces() {
        let p = PathBuf::from(r"C:\Program Files\SkyDial\skydial.exe");
        assert_eq!(run_value(&p), r#""C:\Program Files\SkyDial\skydial.exe""#);
    }

    /// Touches the real HKCU Run key (and restores it): run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn registry_round_trip() {
        let before = crate::win32::run_value_get();
        assert!(
            before.is_none(),
            "SkyDial Run value already set; not touching it"
        );
        set(true).unwrap();
        assert!(is_enabled());
        set(false).unwrap();
        assert!(!is_enabled());
        set(false).unwrap();
    }

    #[test]
    fn matches_only_same_path() {
        let p = PathBuf::from(r"C:\Tools\skydial.exe");
        assert!(matches(&run_value(&p), &p));
        assert!(matches(r#""c:\tools\SKYDIAL.EXE""#, &p));
        assert!(matches(r"C:\Tools\skydial.exe", &p));
        assert!(!matches(r#""C:\Old\skydial.exe""#, &p));
        assert!(!matches("", &p));
    }
}
