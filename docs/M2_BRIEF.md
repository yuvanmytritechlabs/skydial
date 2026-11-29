# M2 brief: transparency, dragging, pin modes, click-through, position memory

Goal: every Transparency and Window/pinning requirement in spec section 3 passes. **Out of scope:** the settings screen, rename/reorder, persisting zones, corrupt-file backup and its notice (all M3), autostart, single instance, and performance work (M4).

## Cleanup (DECISIONS D1/D2)
- Remove the WorkerW pin mode: `attach_worker_w`/`detach_worker_w`, `find_wallpaper_parent`, the 0x052C/EnumWindows code, the WS_CHILD style hooks and the tray entry. `PinMode` becomes `Desktop` and `OnTop` only.
- Remove the `wgpu` feature and the code behind it. Drop `raw-window-handle` if it is no longer used.
- Rename the log to `skydial.log` and log errors and warnings only. Drop the first-frame and post-show diagnostic probes along with the 1 s repaint. Keep the tray "Log diagnostics" item.

## Features
- **Lock position:** a tray check item and a right-click check item. While locked, dragging is disabled; clicks and right-click still work.
- **Text colour:** add a Light/Dark text choice in the right-click menu (radio items) and the tray. Light is white with a dark shadow. Dark is near-black with a light shadow. Text stays fully opaque at every opacity, and so does the empty-state button.
- **Pin mode:** tray items for Desktop (default) and Always on top. Keep the M1 interactive-panel override working in both.
- **Click-through:** keep it toggleable from the tray. While it is on, the right-click menu can't be reached, so the tray is the only way out. That is correct as specified.
- **Window state memory:** add a new `src/settings.rs` (pure) and a TOML file at `%APPDATA%\SkyDial\settings.toml`.
  - M2 fields: `[window] x, y, pin_mode, locked, click_through, opacity, text = "light"|"dark"`, plus `hour24` and `seconds`. Use serde defaults so M3 can add fields without breaking old files.
  - Write safely: write a temp file in the same folder, then replace the real one (`std::fs::rename`, or `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` in win32.rs if rename won't overwrite).
  - Save when a drag ends and when a setting changes, at most once per change. Don't save every frame.
  - A missing file means defaults. If the file fails to parse, log it, use defaults and don't overwrite it until the next change. M3 adds the backup and the user notice.
- **Position:** use physical pixels.
  - First run places the widget top-right of the primary monitor's work area, with a margin.
  - On start, if the saved rect doesn't intersect any monitor's work area by a usable amount (at least 40 px of the title row), move it to the nearest monitor's work area. Use `MonitorFromRect(MONITOR_DEFAULTTONEAREST)` and `GetMonitorInfoW` in win32.rs.
  - After every resize (adding or removing zones, opening the panel), clamp the window into the current monitor's work area, so a widget sitting low grows upward instead of going off-screen.
- **DPI and multiple monitors:** keep the window correct when it is dragged between monitors with different scaling and when scaling changes while the app runs. Re-check the height cap against the current monitor.
- **Sleep/resume and clock change:** handle `WM_POWERBROADCAST` (PBT_APMRESUMEAUTOMATIC) and `WM_TIMECHANGE`. Pick up local zone changes as well (`WM_SETTINGCHANGE`, or recompute local each redraw, whichever is simpler and correct). Request a repaint so the clocks are right at once, and re-apply the pin mode on resume. Confirm the window gets no black or white box after resume.
- **M1 carry-overs:**
  - Show/Hide goes through `ViewportCommand::Visible`, or otherwise keeps winit's visible flag in sync.
  - Show/Hide or a pin change while the add panel is open must not drop the window to the bottom.
  - Re-check the MousePassthrough/WS_EX_LAYERED note.
  - Optionally, draw the add panel below the clocks instead of replacing them. Do this only if it's simple.
- **Aliases (M1 low findings):**
  - Add Mexico (Tijuana, Hermosillo, Cancun, Chihuahua and the rest), Chile (Punta Arenas, Easter), Canada (Regina) and Australia (Hobart, Lord Howe).
  - Make the Indiana test assert the full set.
  - Add one exact-instant DST test, for example America/New_York at 2025-03-09 06:59 and 07:00 UTC.

## Acceptance criteria
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release` all pass. No `wgpu` feature, no WorkerW code.
2. Unit tests in settings.rs:
   - A TOML round-trip.
   - A missing field takes its default.
   - Invalid TOML returns an error, not a panic.
   - An unknown pin_mode value falls back to the default.
3. Unit tests for the position logic, in pure helpers that take rects:
   - An off-screen rect moves onto the nearest work area.
   - A partially visible rect is kept.
   - Clamping after growth keeps the window within the work area.
   - The first-run position is top-right.
4. `unsafe` only in win32.rs with `// SAFETY:` on every block. No unwrap/expect/panic in runtime paths, no network, no continuous repaint.
5. Manual checks:
   - Transparency at 0/35/100% with no artefacts after drag, resize, sleep/resume and a live scaling change.
   - Light and dark text both readable on light and dark wallpaper.
   - Lock position works.
   - Desktop mode survives Win+D. Always on top works.
   - Click-through can always be turned off from the tray.
   - Position, pin mode, lock, opacity, text colour and click-through survive a restart.
   - Position is restored on-screen after the monitor layout changes. Simulate this by editing x/y to off-screen values.
   - Works on a second monitor and at 100–200% scaling.
   - The window grows upward near the bottom edge.

## Risks
- Saving and restoring position across monitors with mixed DPI: winit's outer position and physical pixels have to agree. Test on mixed scaling.
- Sleep/resume black box with glow: if it shows up, recreate or force a full repaint. Report before working around it.
- Zones aren't saved until M3, so they are lost on restart. That is expected in M2.
