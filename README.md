# SkyDial

A transparent world-clock widget for Windows. It shows only the time zones you add, on your desktop, with a per-pixel transparent background.

## Features
- Time zones are chosen only by you. **No zones are preloaded**, by design: first run shows an empty widget with an "Add time zone" button.
- Search all IANA zones by city, region or zone ID (case, spaces and underscores ignored), plus an offline alias list for cities that are not zone names.
- Your own label per zone, rename, reorder, remove. The same zone can appear with different labels.
- Each clock shows label, time, date, offset from your local time, and a Yesterday/Tomorrow marker. DST is handled by `chrono-tz`.
- 12/24-hour, optional seconds, background opacity 0-100% (default 35%), light or dark text with a shadow, text size.
- Borderless, rounded, no taskbar button, draggable, lock position, optional click-through.
- Tray icon, native right-click menu, Settings window, single instance, Start with Windows.

## Build
Stable Rust on `x86_64-pc-windows-msvc`.

```
cargo build --release
```

The output is a single portable `target\release\skydial.exe` (about 5.6 MB). No installer.

## Run
Start `skydial.exe`. A tray icon appears; right-click the widget or the tray icon for the menu. Starting it a second time shows the running widget instead of opening another.

## Settings and log
- Settings: `%APPDATA%\SkyDial\settings.toml` (written safely via a temp file; a corrupt file is backed up as `settings.corrupt-<stamp>.toml` and you start empty).
- Log: `%APPDATA%\SkyDial\skydial.log`.
- Nothing is written next to the exe, so it can live in a read-only folder.

## Time zone search and aliases
Type a city, region or zone ID in the Add panel. Aliases (for example Hyderabad is `Asia/Kolkata`) are listed in [docs/ALIASES.md](docs/ALIASES.md).

## Pin modes
- **Desktop** (default): the widget sits behind normal windows and stays visible after Win+D (Show desktop). It uses the documented `HWND_BOTTOM` Z order only.
- **Always on top**.

Switch from the tray menu (Pin mode).

## Click-through
When on, mouse clicks pass through the widget to whatever is behind it, so you cannot right-click it. Turn it off from the tray icon: right-click the tray icon and untick "Click-through".

## Start with Windows
Off by default. Tick "Start with Windows" in the tray menu or in Settings. It writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `SkyDial`, with the quoted full path of the exe (per user, no admin rights). The registry is the source of truth, and the box is ticked only if the stored path is this exe. If you move the exe, tick it again.

## Performance
Release build, 5 zones, Settings closed, 60 s idle (this machine: 12 logical cores, Intel graphics):

| Case | CPU (% of one core) | Working set | Private bytes |
|---|---|---|---|
| Seconds off | 0.18% | 79.7 MB | 44.4 MB |
| Seconds on | 0.10% | 80.1 MB | 44.6 MB |
| Widget hidden (approx.) | 0.18% | 78.5 MB | n/a |

CPU is well under the 0.5% target. The 60 MB RAM target is **not met**: the working set is about 80 MB, because the Intel OpenGL driver (`igc64.dll` and others) is mapped into the process. Private bytes are about 45 MB.

Opening the Settings window adds about 5 MB while it is open. That memory is released when it closes, and repeated open/close plateaus at about +4.5 MB private.

RAM reductions tried:
- eframe features are already minimal (`default_fonts` and `glow` only).
- The glow defaults are already multisampling 0, depth 0 and stencil 0.
- vsync off gave no gain.
- Segoe UI costs about 1.5 MB.

Decision: the figures are accepted as is. Working-set trimming was rejected because it only changes the number. wgpu was worse (124 MB). A direct Win32 renderer would be a large rewrite.

## Known limitations
- RAM is above the 60 MB target with the OpenGL renderer (see above).
- A position that leaves at least 40 px of the title row visible is kept even if partly off-screen; it is pulled back only after a display change.
- Window opacity of 0% is stored as alpha 1/255 so the widget stays draggable.
- Windows only; no network access, no telemetry.

## Releases are unsigned
Release builds are not code signed, so SmartScreen shows "Unknown publisher". The file details (Properties, Details) show the company, Yuvanmytri Tech labs.

## License
Proprietary. Copyright © 2026 Yuvanmytri Tech labs. All rights reserved. See [LICENSE](LICENSE).
