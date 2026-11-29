# SkyDial handoff — 2026-11-28

Read `CLAUDE.md` (role rules) and `SkyDial_ClaudeCode_Prompt.md` (spec) first.

## Status
- Setup done: `.claude/agents/implementer.md` (sonnet), `validator.md` (opus), `CLAUDE.md`. User confirmed agents in `/agents` and accepted all default answers (see below).
- **M0 CLOSED** 2026-11-29: all manual checks pass on both builds. Decisions in `docs/DECISIONS.md` (glow; documented HWND_BOTTOM; WorkerW + wgpu removed in M2).
- **M1: brief `docs/M1_BRIEF.md` written, awaiting user approval.**
- Brief: `docs/M0_BRIEF.md`.

## Next steps
1. Get the user's manual results (checklist below) for both builds.
2. Write `docs/DECISIONS.md`: rendering backend (glow vs wgpu/DX12), pinning method (bottom vs WorkerW), evidence, known risks (WorkerW is undocumented; Explorer restart; RAM figures).
3. If Win+D or click-through transparency fails on both backends → go/no-go: present evidence and alternatives (direct Win32 layered window, Slint, Tauri) and wait for user decision.
4. Otherwise present the M1 plan and wait for approval.

## Agreed defaults (user said "defaults OK")
- Alias list: hand-curated ~250 entries compiled in, documented in `docs/ALIASES.md`; multi-zone states map to all zones.
- Desktop pin: try documented first; undocumented WorkerW only with user's risk sign-off.
- White text + dark shadow, 14 pt, 24 h, `Sat 28 Nov`, offset `+5h 30m` / `same time`, first position top-right of primary monitor.
- Segoe UI loaded from `C:\Windows\Fonts`, fallback egui font.
- Tray opacity presets 0/10/25/35/50/75/100; free slider in Settings.
- Tray icon drawn in code.
- Commit to `main`.

## Environment notes
- crates.io downloads are flaky ("transfer too slow"); retries eventually succeed. All crates for both backends are cached — use `--offline`. If new crates are needed, the main session runs a `cargo fetch` retry loop (no TLS/revocation changes — that was denied by permissions).
- Builds: glow `cargo build --release` → `target/release/skydial.exe`; wgpu `cargo build --release --no-default-features --features wgpu --target-dir target/wgpu` → `target/wgpu/release/skydial.exe`. Log: `skydial-m0.log` next to the exe; tray "Log diagnostics" dumps style/exstyle/parent/dpi.

## M0 measured so far
- Idle: no continuous repaint (CPU time flat over 5 s). RAM working set 78 MB (glow), 124 MB (wgpu) vs 60 MB target (M4).
- Post-show exstyle 0x190 (TOOLWINDOW, no APPWINDOW) on both backends.

## Carry into M1 (validator low findings)
- `detach_worker_w`: set MODE only after `restore_toplevel` succeeds, or always detach when `GetParent` is non-null.
- MousePassthrough adds WS_EX_LAYERED without `SetLayeredWindowAttributes` — may make widget vanish; verify manually (C1).
- Hide/show via `ViewportCommand::Visible` so winit's VISIBLE flag stays in sync (click-through toggle while hidden can re-show).
- Explorer restart in WorkerW mode: handle `TaskbarCreated` and re-attach or fall back.

## Manual checklist pending (both builds)
T1 transparency 0/35/100% + live video behind · T2 fast drag, no flicker · D1 bottom mode stays behind Notepad · D2 Win+D in bottom · W1 WorkerW + Win+D, above/below icons, draggable · W2 Explorer restart in WorkerW · W3 back to bottom · O1 always on top · C1 click-through on/off, stays transparent · K1 no taskbar/Alt+Tab · K2 rounded corners, drag at 0% · S1 150%/200% scaling live · X1 Exit (also while hidden).
