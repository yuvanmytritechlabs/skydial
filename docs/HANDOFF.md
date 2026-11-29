# SkyDial handoff — 2026-11-29

Read `CLAUDE.md` (role rules) and `SkyDial_ClaudeCode_Prompt.md` (spec) first.

## Status
- **M0 CLOSED** 2026-11-29: all manual checks pass on both builds. Decisions in `docs/DECISIONS.md` (glow; documented HWND_BOTTOM; WorkerW + wgpu removed in M2).
- **M1 CLOSED** 2026-11-29: all manual checks pass (`a1b86ac`, focus fix `73921f7`).
- **M2 CLOSED** 2026-11-29: all manual checks pass (`2a4557d`).
- **M3: implemented, validator PASS (fix round 1), committed. Waiting on user manual checks.** Low carry-overs for M4: right-click again at the same pixel after menu closes may not open (egui pointer lost in modal loop); right-click on the empty-state button opens no menu.

## Next steps
1. Get the user's M1 manual results; on failures, send them to `implementer`, re-validate.
2. Then write the M2 brief (transparency/window/pin/click-through/position memory) including the carry-overs below, and wait for approval.

## Agreed defaults (user said "defaults OK")
- Alias list: hand-curated, compiled in, documented in `docs/ALIASES.md`; multi-zone states map to all zones.
- Desktop pin: documented only (WorkerW rejected, see DECISIONS D2).
- White text + dark shadow, 14 pt, 24 h, `Sat 28 Nov`, offset `+5h 30m` / `same time`, first position top-right of primary monitor.
- Segoe UI loaded from `C:\Windows\Fonts`, fallback egui font.
- Tray opacity presets 0/10/25/35/50/75/100; free slider in Settings.
- Tray icon drawn in code. Commit to `main`.

## Environment notes
- crates.io is flaky; retry `cargo fetch`, then build `--offline`. No TLS/revocation changes.
- Build: `cargo build --release` → `target/release/skydial.exe`. Log `skydial.log` (errors only). Settings `%APPDATA%SkyDialsettings.toml`.

## Measurements
- M1 release: exe 5.6 MB; working set 81.9 MB (private 46.2 MB); idle CPU flat. Target 60 MB → M4.

## Carry into M2
- Remove WorkerW code + tray entry, and the `wgpu` feature (DECISIONS D1/D2).
- Clamp window to monitor work area after resize (grows off-screen bottom now).
- Rename/trim M0 log to errors only; drop 1 s post-show repaint probe.
- MousePassthrough adds WS_EX_LAYERED without `SetLayeredWindowAttributes` — C1 passed, re-check.
- Hide/show via `ViewportCommand::Visible` so winit's VISIBLE flag stays in sync.
- Optional: add panel shown below clocks instead of replacing them.
- Show/Hide or Pin change while add panel open re-pins to bottom; skip re-pin while INTERACTIVE.
- Aliases: Mexico/Chile/Canada(Regina)/Australia(Hobart, Lord Howe) missing zones; tighten Indiana test to full set; exact-instant DST tests.

## M1 manual checklist
1 first run: only Add button · 2 at 0% opacity button visible + draggable · 3 add Hyderabad → IST, label prefilled · 4 duplicate blocked, "Amma" label OK · 5 Auckland/Honolulu day marker · 6 right-click: Add, Remove ›, 24-hour, Seconds · 7 tray Add while hidden reopens · 8 remove all → empty state · 9 ~30 zones scroll, no flash · 10 minute/second ticks, CPU ~0 · 11 no black frame on panel open/close · 12 M0 regression (Win+D, on-top, click-through, exit) · 13 sleep/time-change recovers · 14 scaling / second monitor.
