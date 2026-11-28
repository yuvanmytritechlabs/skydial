# Claude Code Prompt: SkyDial - Transparent World Clock Widget for Windows

> **How to start**
> 1. Create an empty folder, e.g. `C:\VCS\YMTL\skydial`, and open a terminal there.
> 2. Make sure `CLAUDE_CODE_SUBAGENT_MODEL` is not set. It can override the per-agent models. In PowerShell, `echo $env:CLAUDE_CODE_SUBAGENT_MODEL` should print nothing. Also check the `env` block in your Claude Code settings.
> 3. Run `claude --model opus`.
> 4. Paste everything below the line.

---

## 1. Goal
Build **SkyDial**, a lightweight, **transparent** Windows desktop widget in **Rust** that shows the current time in the time zones I choose. I will use it on my own Windows laptop. Use `SkyDial` as the product name and `skydial` for the package and executable.

## 2. Model roles (mandatory)

| Role | Model | Responsibility |
|---|---|---|
| Main session | Opus | Planning, architecture, task briefs, review decisions, talking to me |
| `implementer` subagent | Sonnet | All source code, tests, build configuration and code fixes |
| `validator` subagent | Opus | Independent verification of each milestone |

Your first task is to create these two files:
- `.claude/agents/implementer.md` with `model: sonnet` in the frontmatter. It implements only the brief it is given, runs the checks, and reports files changed, command results and anything left undone. It does not commit or change scope.
- `.claude/agents/validator.md` with `model: opus` in the frontmatter. It reviews the diff against this prompt and the milestone's acceptance criteria, runs the checks itself, and returns **PASS** or **FAIL** with evidence for each criterion. It must not edit source files. It must not rely on the implementer's report as proof.

Each file needs `name` and `description` fields too. After creating them, stop and ask me to confirm they appear in `/agents`. If they don't, I will restart the session.

Rules:
- The main session **must not write or edit source code**, even for a one-line fix. Delegate it to `implementer`. The main session may write the agent files, `docs/` and `CLAUDE.md`.
- Never use a general-purpose or other agent for implementation.
- If a subagent can't be started or runs on the wrong model, stop and tell me. Do not continue on another model.
- Record these rules in `CLAUDE.md` so they apply after a restart or context compaction.

### Loop for each milestone
1. **Plan (Opus):** write the task brief with files, approach, acceptance criteria and risks.
2. **Implement (Sonnet):** delegate the brief to `implementer`.
3. **Validate (Opus):** delegate to `validator`, giving it the acceptance criteria.
4. **Fix:** on FAIL, send the findings to `implementer`, then validate again. After 3 failed rounds, stop and ask me.
5. **Commit:** on PASS, commit with a conventional-commit message.
6. **Review:** give me a short summary, the validation result and manual test steps. **Stop and wait for my approval.**

## 3. Functional requirements

### Time zones are chosen only by me
- The widget shows **only** the time zones I have added. Nothing else appears.
- **No preloaded or default zones.** Don't add my local zone, UTC or any sample city automatically.
- On first run, or when the list is empty, show only an empty state with an **Add time zone** button. It must be visible even at 0% background opacity.
- **Add:** searchable list of all IANA zones in `chrono-tz`. Search by city, region or zone ID, ignoring case, spaces and underscores.
- Many cities aren't IANA zone names (e.g. Hyderabad is covered by `Asia/Kolkata`, Michigan mostly by `America/Detroit`). Include a small offline alias list for common cities and states so I can find them. Tell me how it is sourced and what it covers.
- I can give each added zone my own label (e.g. "Hyderabad" or "Amma"). Block exact duplicates (same zone and label), but allow one zone with different labels.
- **Remove, rename and reorder** zones at any time. Removing the last one returns to the empty state.
- Changes show immediately, with no restart, and persist across restarts.
- Add is available from both the tray menu and the widget's right-click menu.
- No fixed small limit on the number of zones. The widget resizes to fit them and scrolls if it would be taller than the screen.
- If settings contain an invalid zone ID, skip it, tell me, and keep the other zones. Don't replace it with another zone.

### Clocks
- Each clock shows my label, time, day/date and offset relative to my laptop's local time.
- Mark clocks that are on a different day (Yesterday / Tomorrow).
- Use IANA zone names with `chrono` and `chrono-tz`. Handle daylight saving automatically. No hardcoded offsets.
- 12/24-hour toggle. Seconds toggle, off by default.

### Transparency
- True per-pixel window transparency, so the wallpaper or window behind is visible. Not a solid or fake-wallpaper background.
- Background opacity adjustable from **0% to 100%**, default 35%. Changes apply immediately.
- Text stays **fully opaque** at every background opacity.
- Text must stay readable on light and dark wallpapers: provide a text shadow or outline, plus light and dark text options.
- No black or white box, border artefacts or flicker, including after drag, resize, sleep/resume and display scaling changes.
- At 0% opacity the widget must still be easy to move, for example by dragging the text or showing a faint hover background.
- Optional **click-through** mode (clicks pass to whatever is behind). It must always be possible to turn it off from the tray icon.

### Window and pinning
- Borderless, rounded corners, no taskbar button, draggable.
- **Lock position** option.
- Two pin modes, switchable from the tray:
  - **Desktop** (default): sits behind normal app windows. Target: it stays visible after Win+D.
  - **Always on top**.
- Remember position and mode. If the saved position is off-screen (monitor removed), move it back into view.
- Work correctly at 100% to 200% display scaling and across multiple monitors.

### Tray, settings and startup
- Tray menu: show/hide, add time zone, pin mode, lock position, click-through, opacity, settings, start with Windows, exit.
- Settings: add, remove, rename and reorder zones; time format, seconds, opacity, text colour and size.
- Save settings as TOML in `%APPDATA%\SkyDial\`. Write safely (temp file, then replace). If the file is corrupt, back it up, tell me, and start with default settings and an empty zone list, without crashing.
- Start with Windows is off by default, per user, with no admin rights needed.
- Only one instance may run.

## 4. Technical constraints
- Stable Rust, `x86_64-pc-windows-msvc`.
- Prefer `eframe`/`egui`. Use the `windows` crate for Win32 behaviour and `tray-icon` for the tray. Use `serde` and `toml` for settings.
- Check current crate versions and APIs before using them. Don't rely on memory. Commit `Cargo.lock`.
- Keep time and settings logic separate from UI and Win32 code so it can be unit tested.
- Keep `unsafe` in one Win32 module, with a `// SAFETY:` comment on every block.
- No network access, no telemetry, no admin rights.
- Efficient redraw: once per second with seconds shown, otherwise on each minute change, plus on user input. No continuous repaint loop. Handle clock changes and sleep/resume correctly.
- Targets (measure the release build and report): idle CPU below 0.5% average, RAM below 60 MB. If the chosen UI stack can't meet them, report the figures and options.
- Release output: a portable `skydial.exe`. No installer for now.

## 5. Milestones

| # | Milestone | Acceptance criteria |
|---|---|---|
| M0 | **Feasibility spike:** transparent borderless window, opacity change, desktop pin mode, tray icon | Real transparency confirmed on this laptop; Win+D behaviour tested; rendering backend and pinning approach recorded in `docs/DECISIONS.md` |
| M1 | Clock core, zone list, add/search/remove and widget display | First run shows no clocks; only added zones appear; removing all returns the empty state; search and alias tests pass; fake-clock tests cover DST changes (US and UK), half-hour offsets and day differences |
| M2 | Transparency, dragging, pin modes, click-through, position memory | All transparency and window requirements in section 3 pass |
| M3 | Tray, full settings screen (rename, reorder, display options), persistence | Zones and settings survive restart; corrupt file and invalid zone ID handled as specified; single instance works |
| M4 | Start with Windows, performance, polish, release build, README | Section 4 targets measured; release `.exe` runs from a clean folder |

In M1, zones may be held in memory until persistence arrives in M3. Test fixtures may use sample zones, but the app must not ship with any.

**M0 is a go/no-go gate.** Transparency and desktop pinning are the main risks. If `eframe` can't do both reliably, including trying its other rendering backend, show me the evidence and compare alternatives (Slint, Tauri, direct Win32 layered windows). Wait for my decision before M1. Don't quietly drop a requirement. Desktop pinning should use documented Windows APIs where possible; if only an undocumented technique works, tell me the risk first.

## 6. Validation standard
For every milestone, `validator` must:
- Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release`.
- Check each acceptance criterion and cite the evidence (test, command output or code location).
- Look for panics, `unwrap` in runtime paths, scope creep and unmet requirements.
- Mark visual and OS behaviour (transparency, Win+D, scaling, multiple monitors, sleep/resume) as **NEEDS MANUAL CHECK** unless it actually observed it. Give me a checklist with expected results.

A PASS on automated checks doesn't count as proof of visual behaviour. The milestone closes only after I confirm the manual checks.

## 7. Start now
1. Create the two agent files and `CLAUDE.md`, then pause for the `/agents` confirmation.
2. Check the toolchain (`rustc`, `cargo`, MSVC build tools, `git`) and tell me what is missing. Ask before installing anything.
3. Ask all your questions in one batch, with a proposed default for each.
4. Present the plan for M0 and wait for my approval.
