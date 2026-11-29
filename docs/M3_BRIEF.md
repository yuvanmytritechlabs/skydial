# M3 brief: tray, settings screen, persistence, single instance

Goal: zones and every setting survive a restart. A full settings screen. Corrupt files and invalid zone IDs are handled as the spec says. Only one instance can run. **Out of scope:** Start with Windows (M4, including its tray item), performance work and the README (M4).

## Persistence (src/settings.rs, pure)
- Add `[[zones]]` with `tz = "Asia/Kolkata"` and `label = "Hyderabad"`. Order is kept, and the list is empty by default. Also add `text_size` (points, default 14, clamped to 10–28 on load).
- An M2 file without these fields must still load. Add a test for it.
- On load, entries whose zone ID doesn't parse as `Tz` are **skipped, not replaced**. Return them as a list of warnings, e.g. `"Mars/Olympus" (label "X")`. Keep every valid zone.
  - A zone that is an exact duplicate in the file is also skipped, with a warning.
- **Corrupt file:**
  - Copy it to `settings.corrupt-YYYYMMDD-HHMMSS.toml` in the same folder.
  - Start with defaults and an empty zone list. Never crash.
  - Show a notice (see below). The next change writes a fresh file.
- Every zone change (add, remove, rename, reorder) saves immediately through the existing once-per-change `persist()`.
- **Invalid zones stay in the file until the user changes something.** Until then, `persist()` must not rewrite the file just because of the load result. Once the user does change something, it is acceptable to write the file without the invalid zones; the notice already told the user. Add a test.

## Notices
- A small dismissable banner at the top of the widget lists the load problems: a corrupt file that was backed up (with its path), and any skipped invalid zones. It has a ✕ button, stays readable at 0% opacity, and is also logged.

## Settings screen
- Open it from the tray item "Settings…" and the right-click item "Settings…".
- It is a separate normal window: decorated, resizable, about 420×520, with a taskbar button so it can be found. Use `show_viewport_immediate` or a deferred viewport, whichever eframe 0.37 supports cleanly with the transparent main window. Check the API in the registry source.
- If it is already open, opening it again focuses it.
- Closing it does not exit the app.
- It works while the widget is hidden and while click-through is on.
- **Zones section:** a list with, per row, the label (editable inline, committed on Enter or focus loss), the zone ID, ↑ and ↓ buttons, and a Remove button.
  - Renaming to an exact duplicate (same zone, same label) is refused with an inline message.
  - A blank label reverts to the previous one.
  - An "Add time zone" button opens the same search/add UI (reuse the M1 panel code, don't duplicate it). Typing must work: the settings window is a normal activatable window.
- **Display section:** 24-hour, Seconds, Opacity (a slider 0–100, applied live), Text colour (Light/Dark), Text size (a slider 10–28 pt, applied live, and the widget resizes).
- Every change applies to the widget immediately and stays in sync with the tray and right-click check marks.
- Put the zone list operations in pure `ZoneList` methods with unit tests: `rename(idx, label) -> Result`, `move_up` and `move_down`, with bounds checking and no panics.

## Tray
- The menu reads: Show/Hide · Add time zone · Pin mode › (Desktop / Always on top) · Lock position · Click-through · Opacity › presets · Text colour › · Settings… · Exit.
- Its check marks always reflect the current state.

## Single instance (win32.rs)
- At start, create a named mutex `Local\SkyDial.SingleInstance`.
- If it already exists, find the running instance's window and show it, then exit with code 0. A registered window message or `FindWindowW` on a unique class or title is fine; pick the simpler one that works with winit.
- Nothing must panic if signalling fails. Just exit.

## Acceptance criteria
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release` all pass.
2. Tests:
   - A settings round-trip with zones (order kept).
   - An M2 file loads.
   - An invalid zone is skipped with a warning and the other zones are kept.
   - A duplicate in the file is skipped.
   - Corrupt input produces a backup path plus defaults. Test this with a temp dir.
   - `text_size` is clamped.
   - ZoneList rename (duplicate refused, blank rejected), move_up and move_down at the ends.
3. `unsafe` only in win32.rs, each block with a `// SAFETY:` comment. No unwrap, expect or panic in runtime paths. No network. No default zones. No continuous repaint: the settings window must also be idle when nothing changes.
4. Manual checks:
   - Zones (with labels and order) and every setting survive a restart.
   - Rename, reorder and remove in Settings update the widget immediately.
   - Removing the last zone shows the empty state.
   - A corrupt file is backed up, a notice is shown and the app starts empty.
   - With a hand-edited invalid zone ID, the notice shows, the other zones load, and no substitute zone appears.
   - Launching a second copy shows the first and exits.
   - Settings works while the widget is hidden and while click-through is on.
   - The text size slider resizes the widget with no artefacts.
   - Tray check marks match the settings window.

## Risks
- Multiple viewports with a transparent main window on glow: the second window must not break transparency or bring back continuous repaint. Report early if it does.
- The settings window must not inherit the main window's DesktopBottom subclass. Only the widget HWND is subclassed.
- The single-instance window lookup must not match the settings window or other apps.
