# M4 brief: start with Windows, performance, polish, release, README

Goal: finish the spec. Section 4 targets are measured and reported, and the release `.exe` runs from a clean folder.

## Start with Windows
- Add a tray check item "Start with Windows" and the same checkbox in Settings. Default off.
- Use per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `SkyDial` = `"<full exe path>"`. No admin rights.
- The registry is the source of truth. Read it at startup for the check state, and don't duplicate it in settings.toml.
- If the exe has moved since the value was written, the check shows on only if the path matches. Toggling on rewrites it.
- Win32 registry calls go in win32.rs (`RegSetValueExW`, `RegDeleteValueW`, `RegGetValueW`), each with a SAFETY comment.
- Keep path comparison/quoting in a pure helper with a unit test.

## Font (agreed default, still missing)
- Load Segoe UI from `%WINDIR%\Fonts\segoeui.ttf` at startup and make it the proportional font.
- If it can't be read, fall back to egui's default font silently, with a warning in the log.
- Use `GetWindowsDirectoryW` or the `WINDIR` env var. No hardcoded `C:`.

## Polish (M3 low carry-overs)
- Right-clicking again at the same pixel after the native menu closes must open it again.
- Right-clicking the empty-state "Add time zone" button must also open the menu.
- Cap the widget width at the monitor's work-area width. Large text sizes on a small screen currently go off-screen sideways.

## Performance (measure the release build and report)
- **Idle CPU:** average over 60 s with 5 zones, for seconds off and seconds on. Target below 0.5%. Also measure with the widget hidden.
- **RAM:** report working set and private bytes after 60 s idle, with 5 zones and the Settings window closed. Target below 60 MB.
- Current figures (M2/M3): working set 78 MB, private 45 MB. Most of the working set is probably the OpenGL driver.
- Try honest reductions and measure each one:
  - Drop eframe features you don't need.
  - Check that the font atlas and texture sizes are reasonable.
  - Make sure no second GL context lingers after Settings closes.
  - Check what memory the closed settings viewport keeps.
  - Try glow options such as `multisampling: 0`, `depth_buffer: 0` and `vsync`.
- **Don't** use working-set trimming (`EmptyWorkingSet`/`SetProcessWorkingSetSize`) just to make the number look good. If 60 MB isn't reachable, report the figures, what you tried, and the options (for example trimming, a different backend, or a direct Win32 renderer). The main session will put them to the user.

## Release and README
- Release profile as now. The output is a single portable `target\release\skydial.exe`.
- Check that it runs from a fresh empty folder on this machine: copy the exe alone to a temp dir, run it, and confirm it doesn't depend on the target dir or a log or config file sitting next to it.
- Where does `skydial.log` go now? If it's still next to the exe, move it to `%APPDATA%\SkyDial\skydial.log`. A portable exe in Program Files or a read-only folder must not fail.
- **README.md** (repo root), short:
  - What it is and a feature list.
  - How to build (toolchain, `cargo build --release`).
  - How to run.
  - Where settings and the log live.
  - Time zone search and aliases, with a link to `docs/ALIASES.md`.
  - Pin modes, including the Desktop mode Win+D behaviour, and click-through (how to turn it off from the tray).
  - Start with Windows.
  - The measured performance figures.
  - Known limitations.
  - No preloaded zones, by design.

## Acceptance criteria
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release` all pass.
2. A unit test for the Run-key path helper.
3. `unsafe` only in win32.rs, each block with a SAFETY comment. No unwrap, expect or panic in runtime paths. No network. No default zones.
4. Performance figures are measured and reported as above, with the method. CPU is below 0.5%. RAM is either below 60 MB, or reported with what was tried and the options.
5. The release exe runs from a clean folder. The log and settings go to `%APPDATA%\SkyDial`.
6. README.md exists and is accurate.
7. Manual checks:
   - Start with Windows on, then sign out and in: SkyDial starts. Turn it off: it doesn't start.
   - The Settings checkbox and the tray check mark stay in sync.
   - The Segoe UI font is visible.
   - Right-clicking twice in place works, and right-clicking the empty-state button works.
   - A large text size on a small screen fits in width.
   - A full regression of the M0–M3 checks in short form.

## Risks
- RAM target may not be reachable with OpenGL; report it rather than hide it.
- Loading Segoe UI adds about 1 MB of font data plus atlas memory. Measure memory with and without it.
