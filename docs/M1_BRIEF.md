# M1 brief: clock core, zone list, add/search/remove, widget display

Goal: the widget shows the zones the user adds and nothing else. Zones stay in memory for now; persistence comes in M3. **Out of scope:** persistence, rename/reorder, the settings screen, pin-mode cleanup and the WorkerW removal (both M2), autostart, single instance.

New crates: `chrono` and `chrono-tz`. Verify the current versions and APIs against registry source, not memory. crates.io is flaky, so retry `cargo fetch` until it succeeds. Don't change TLS settings.

## Files
- **src/clock.rs** (pure, no egui/Win32): `ClockOpts { hour24: bool, seconds: bool }`. Add a function that is generic over the local `TimeZone`, so tests can inject a fixed "laptop" zone: `fn view<L: TimeZone>(zone: Tz, label: &str, now: DateTime<Utc>, local: &L, opts) -> ClockView { label, time, date, offset, day: Same|Yesterday|Tomorrow }`.
  - Date format: `Sat 28 Nov`. Times: `14:05` or `2:05 PM`, with `:ss` when seconds are on.
  - Offset is measured against laptop local time at `now`: `same time`, `+5h 30m`, `-1h`, `+45m`. Use no hardcoded offsets anywhere.
  - Add `fn next_redraw(now, opts) -> Duration`, which returns the time to the next second or minute boundary.
- **src/zones.rs** (pure):
  - `ZoneList { entries: Vec<Zone { tz: Tz, label: String }> }`.
  - `add` returns `Err(Duplicate)` when the zone and label are both the same. The same zone with a different label is allowed. A blank label defaults to the city part of the zone ID.
  - `remove(idx)`.
  - `search(query) -> Vec<Hit { tz, display, via_alias: Option<&str> }>` covers every `chrono_tz::TZ_VARIANTS` entry plus the aliases.
  - Normalize text by lowercasing it and stripping spaces, `_` and `-`. A query matches a zone if it is a substring of the zone ID, its region or its city. Order results with exact matches first, then prefix matches, then other substring matches.
- **src/aliases.rs**: `static ALIASES: &[(&str, &[&str])]`, about 250 hand-curated entries. Cover major cities that aren't IANA names (Hyderabad, Bangalore, Mumbai → Asia/Kolkata; San Francisco, Seattle → America/Los_Angeles) and US/Canadian/Australian/Indian states and provinces (Michigan → America/Detroit; Indiana → its zones; Texas → America/Chicago + America/Denver). States that span several zones list all of them. A test checks that every target zone parses as a `Tz`.
- **docs/ALIASES.md**: explain how the list is sourced (hand-curated from IANA `zone1970.tab` comments and general geography; offline, no network) and what it covers, and list the multi-zone states.
- **src/main.rs** (UI):
  - Empty state: an **Add time zone** button that stays visible and opaque at 0% background opacity.
  - Clock rows show label, time, date, offset, and a Yesterday/Tomorrow marker.
  - The add panel opens inline in the widget, which resizes to fit. It has a search box (focused on open), a scrollable results list, a label field and Add/Cancel buttons. A duplicate shows an inline message.
  - The right-click menu has Add time zone, Remove › <each label>, 24-hour (check) and Seconds (check). Defaults are 24 h on and seconds off.
  - The widget resizes to fit its rows. If it would be taller than the monitor, it scrolls instead (ScrollArea).
  - Redraw with `request_repaint_after(clock::next_redraw(..))`, never continuously.
  - Keep the existing M0 opacity, pin and tray behaviour working. Remove the M0 debug text.
- **src/tray.rs**: add an "Add time zone" menu item that opens the add panel and shows the widget if it is hidden.

## Acceptance criteria
1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo build --release` all pass.
2. No zone exists at startup. Code and tests contain no default zone. Sample zones appear only in `#[cfg(test)]`.
3. Fake-clock tests, using fixed `now` values and fixed local zones:
   - US DST start and end (America/New_York from a laptop in Europe/London, around March and November).
   - UK DST (Europe/London from a laptop in Asia/Kolkata).
   - Half-hour and 45-minute offsets (Asia/Kolkata, Asia/Kathmandu, Australia/Adelaide).
   - Yesterday/Tomorrow at day boundaries (Pacific/Auckland and Pacific/Honolulu).
   - `same time` text.
   - The 12 h format and seconds formatting.
4. Search tests: `hyderabad`, `HYDERABAD` and `hy der abad` find Asia/Kolkata via an alias. `new york`, `new_york` and `newyork` find America/New_York. `kolkata` finds the zone directly. `michigan` finds America/Detroit. A multi-zone state returns every zone it maps to.
5. ZoneList tests: an exact duplicate is rejected, the same zone with a different label is accepted, and removing the last entry leaves the list empty.
6. `next_redraw` tests cover second and minute boundaries.
7. `unsafe` appears only in win32.rs. There is no unwrap/expect/panic in runtime paths, no network access and no continuous repaint.
8. Manual checks: the first run shows only the Add button, including at 0% opacity. Adding Hyderabad shows the correct time. Removing every zone returns to the empty state. Add works from the tray and from the right-click menu. Many zones scroll. Times change on the minute, or every second when seconds are on.

## Risks
- The size of `chrono-tz` affects RAM and exe size; record both figures.
- Resizing the inline panel has to keep transparency intact: no black flash on resize.
- Alias accuracy: states are approximate. The docs must say so.
