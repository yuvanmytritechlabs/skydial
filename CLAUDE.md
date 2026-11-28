# SkyDial — project rules

Spec: `SkyDial_ClaudeCode_Prompt.md` (source of truth). Decisions: `docs/DECISIONS.md`.

## Model roles (mandatory, survive restarts/compaction)
| Role | Model | Responsibility |
|---|---|---|
| Main session | Opus | Planning, architecture, task briefs, review decisions, talking to the user |
| `implementer` subagent | Sonnet | All source code, tests, build configuration and code fixes |
| `validator` subagent | Opus | Independent verification of each milestone |

- The main session **must not write or edit source code** (including `Cargo.toml`, build scripts, tests), even a one-line fix. Delegate to `implementer`. The main session may write only `.claude/agents/*`, `docs/` and `CLAUDE.md`.
- Never use general-purpose or any other agent for implementation.
- If a subagent can't start or runs on the wrong model, stop and tell the user. Do not continue on another model.

## Milestone loop
1. **Plan (Opus):** task brief — files, approach, acceptance criteria, risks.
2. **Implement:** delegate brief to `implementer`.
3. **Validate:** delegate to `validator` with the acceptance criteria.
4. **Fix:** on FAIL, send findings to `implementer`, re-validate. After 3 failed rounds, stop and ask the user.
5. **Commit:** on PASS, conventional-commit message.
6. **Review:** short summary, validation result, manual test steps. **Stop and wait for user approval.**

M0 is a go/no-go gate: if transparency + desktop pinning can't be done reliably with eframe (both backends), present evidence and alternatives and wait for the user's decision. Never quietly drop a requirement. Tell the user the risk before relying on undocumented Windows techniques.

## Code rules
- Stable Rust, `x86_64-pc-windows-msvc`. `eframe`/`egui`, `windows`, `tray-icon`, `chrono`/`chrono-tz`, `serde`/`toml`. Verify crate versions/APIs before use. Commit `Cargo.lock`.
- Time and settings logic separate from UI/Win32, unit tested.
- All `unsafe` in one Win32 module, `// SAFETY:` on every block.
- No `unwrap` in runtime paths, no network, no telemetry, no admin rights.
- No preloaded/default time zones in the app (sample zones only in tests).
- Redraw once/sec with seconds shown, else on minute change, plus input. No continuous repaint.
- Checks: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`.
