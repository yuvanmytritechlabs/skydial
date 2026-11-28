# M0 brief — feasibility spike (go/no-go)

Goal: prove a transparent borderless egui window with live opacity, desktop pin mode (Win+D test), always-on-top, click-through and a tray icon. Spike, but structured so M1 can grow from it. **Out of scope:** clocks, settings, persistence, single-instance, autostart.

Crates (verify APIs against registry source in `~/.cargo/registry/src` or docs.rs, not memory): eframe 0.37, egui 0.37, windows 0.62, tray-icon 0.27. raw-window-handle only if needed for the HWND.

## Files
- **Cargo.toml**: package `skydial`. Features `glow` (default) and `wgpu`, mapped to eframe's renderer features: `cargo build --release` = glow; `cargo build --release --no-default-features --features wgpu` = wgpu, DX12 backend if eframe allows selecting it. Release profile tuned for size. `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`. Diagnostics also appended to `skydial-m0.log` next to the exe.
- **src/main.rs**: ViewportBuilder transparent, no decorations, no taskbar, ~260x120. `clear_color` = `[0,0,0,0]`. Rounded rect background (radius ~12), black at alpha = opacity (default 35%). Text "SkyDial M0" + line with backend name, pin mode, opacity %; fully opaque white with 1 px dark shadow. Spike-only opacity slider 0..=100. Drag anywhere (also over text at 0%) → `ViewportCommand::StartDrag`. Faint hover background so it's findable at 0%. No continuous repaint: repaint only on input and tray events (tray handlers forward to a channel and call `ctx.request_repaint()`).
- **src/win32.rs**: ONLY module with `unsafe`; `// SAFETY:` on every block. Safe wrappers:
  - `apply_tool_window(hwnd)`: add WS_EX_TOOLWINDOW, remove WS_EX_APPWINDOW.
  - `set_pin_mode(hwnd, PinMode { DesktopBottom, DesktopWorkerW, OnTop })`:
    - DesktopBottom (documented): clear TOPMOST, `SetWindowPos(HWND_BOTTOM, NOMOVE|NOSIZE|NOACTIVATE)`, subclass (`SetWindowSubclass`) handling WM_WINDOWPOSCHANGING to force HWND_BOTTOM while in this mode; avoid raise on click if feasible (WM_MOUSEACTIVATE). Current mode in a global atomic.
    - DesktopWorkerW (undocumented, experimental): `Progman` + `SendMessageTimeout(0x052C)`, EnumWindows to find the WorkerW / SHELLDLL_DefView layer (handle both pre- and post-Win11-24H2 layouts), `SetParent` onto it, fix styles and coordinates; log what was found. Switching away restores parent null, styles and position.
    - OnTop: unparent if needed, `HWND_TOPMOST`.
  - `set_click_through(hwnd, bool)`: toggle WS_EX_TRANSPARENT (and WS_EX_LAYERED only if it doesn't break swapchain transparency; log outcome).
  - `diagnostics(hwnd) -> String`: style, exstyle, parent, DPI, rect.
  - Try `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND)`.
- **src/tray.rs**: icon drawn in code (32x32 RGBA dial). Menu: Show/Hide; Pin mode (Desktop (bottom) / Desktop (WorkerW, experimental) / Always on top) as check items; Opacity presets 0,10,25,35,50,75,100; Click-through check item (always toggleable); Log diagnostics; Exit (clean close). Create on main thread inside eframe creation closure.

HWND from eframe CreationContext. On startup: tool window + DesktopBottom. Do pinning purely via win32.rs (no conflicting ViewportCommand window levels).

## Acceptance criteria
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` pass; wgpu build + clippy (`--no-default-features --features wgpu`) pass.
2. `unsafe` only in `src/win32.rs`, every block has `// SAFETY:`; no unwrap/expect/panic in runtime paths; no network.
3. Real per-pixel transparency at 0/35/100%, text opaque, no black box/flicker after drag — per backend. (manual)
4. Desktop mode A or B stays visible after Win+D and sits behind normal windows. (manual)
5. Always-on-top works; click-through can be turned off from tray. (manual)
6. No taskbar button, rounded corners, draggable at 0%. (manual)
7. Correct at 100% and 150–200% scaling, including changing while running. (manual)
8. `docs/DECISIONS.md` records backend + pinning choice with evidence (written by main session after manual results).
