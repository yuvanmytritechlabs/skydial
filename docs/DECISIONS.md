# SkyDial decisions

## D1 — UI stack: eframe/egui, glow backend (M0, 2026-11-29)
**Decision:** keep eframe 0.37 with the **glow** (OpenGL) renderer. The wgpu feature is removed in M2.

**Evidence (M0 spike, commit `66284fe`, user's manual checks 2026-11-29):** all 13 manual checks passed on both glow and wgpu: T1/T2 transparency and drag, D1/D2 bottom pin plus Win+D, W1–W3 WorkerW, O1 on top, C1 click-through, K1/K2 taskbar/corners, S1 scaling, X1 exit. Idle redraw is not continuous (CPU time stayed flat for 5 s).

**Why glow:** both backends behave the same, and glow uses less memory: a 78 MB working set against 124 MB for wgpu. It also builds faster and pulls in fewer crates.

**Known risk:** 78 MB is above the 60 MB target. We will measure and trim it in M4 (fonts, texture atlas, allocator). If it can't get below 60 MB, report it with options. Don't switch stacks without telling the user.

## D2 — Desktop pin: documented `HWND_BOTTOM` (M0, 2026-11-29)
**Decision:** desktop mode uses `SetWindowPos(HWND_BOTTOM)` plus a `WM_WINDOWPOSCHANGING` subclass that keeps the window at the bottom. These are documented APIs only. The window is a tool window (`WS_EX_TOOLWINDOW`, no `WS_EX_APPWINDOW`; exstyle 0x190).

**Evidence:** D1 (stays behind Notepad) and D2 (still visible after Win+D) passed on both backends.

**Rejected: WorkerW reparenting.** It also passed W1–W3, but it relies on an undocumented Progman message (0x052C) and on a window layout that changed in Win11 24H2. It also needs Explorer-restart handling. The documented method already meets the Win+D target, so M2 removes the WorkerW code and the tray entry for it. Bring it back only if bottom mode regresses, and only after the user signs off on the risk.

## D3 — Click-through
`WS_EX_TRANSPARENT` toggled via win32.rs; always toggleable from tray. C1 passed (stays transparent). Revisit the `WS_EX_LAYERED` note in M2.

## D4 — Off-screen handling (M2, 2026-11-29)
On start and after a drag, a position that leaves at least 40 px of the title row visible is kept, even if the widget is partly off the screen edge. Growth may only clamp the part that grew. When the display layout changes (WM_DISPLAYCHANGE), the widget is pulled fully back into the work area. The user was told about this difference and raised no objection.

## D5 — Tray "Log diagnostics" removed (M3, 2026-11-29)
The M3 tray menu follows the spec list exactly. The M0/M2 diagnostics item and `win32::diagnostics` were removed. Errors still go to `skydial.log`.

## D6 — Right-click menu is native (M3, 2026-11-29)
egui popups are clipped to the small widget window, so the right-click menu uses a native popup menu, the same mechanism the tray menu uses.

## D7 — RAM target accepted as not met (M4, 2026-11-29)
Measured on the release build with 5 zones, 60 s idle: working set 79–86 MB, private about 45 MB. Idle CPU about 0.1–0.2% of one core, which meets its target.

Most of the working set is the Intel OpenGL driver (igc64.dll and others), which is mapped into the process when the GL context is created.

Options considered:
- Working-set trimming: rejected, because it only changes the number Task Manager shows.
- wgpu: worse, at 124 MB.
- A direct Win32 layered renderer: a large rewrite.

**The user chose to accept the figures as is.**
