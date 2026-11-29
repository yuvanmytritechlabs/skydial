//! Pure clock maths: no UI, no Win32. The laptop's local zone is injected so tests can fix it.

use std::time::Duration;

use chrono::{DateTime, Datelike, Offset, TimeZone, Utc};
use chrono_tz::Tz;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockOpts {
    pub hour24: bool,
    pub seconds: bool,
}

impl Default for ClockOpts {
    fn default() -> Self {
        ClockOpts {
            hour24: true,
            seconds: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    Same,
    Yesterday,
    Tomorrow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockView {
    pub label: String,
    pub time: String,
    pub date: String,
    pub offset: String,
    pub day: Day,
}

/// Builds the display data for one zone, relative to the laptop's `local` zone at `now`.
pub fn view<L: TimeZone>(
    zone: Tz,
    label: &str,
    now: DateTime<Utc>,
    local: &L,
    opts: ClockOpts,
) -> ClockView {
    let z = now.with_timezone(&zone);
    let l = now.with_timezone(local);
    let fmt = match (opts.hour24, opts.seconds) {
        (true, false) => "%H:%M",
        (true, true) => "%H:%M:%S",
        (false, false) => "%-I:%M %p",
        (false, true) => "%-I:%M:%S %p",
    };
    let (zd, ld) = (z.date_naive(), l.date_naive());
    let day = match zd.num_days_from_ce().cmp(&ld.num_days_from_ce()) {
        std::cmp::Ordering::Less => Day::Yesterday,
        std::cmp::Ordering::Equal => Day::Same,
        std::cmp::Ordering::Greater => Day::Tomorrow,
    };
    let diff = i64::from(z.offset().fix().local_minus_utc())
        - i64::from(l.offset().fix().local_minus_utc());
    ClockView {
        label: label.to_owned(),
        time: z.format(fmt).to_string(),
        date: z.format("%a %d %b").to_string(),
        offset: offset_text(diff / 60),
        day,
    }
}

fn offset_text(minutes: i64) -> String {
    if minutes == 0 {
        return "same time".into();
    }
    let sign = if minutes < 0 { '-' } else { '+' };
    let (h, m) = (minutes.abs() / 60, minutes.abs() % 60);
    match (h, m) {
        (0, m) => format!("{sign}{m}m"),
        (h, 0) => format!("{sign}{h}h"),
        (h, m) => format!("{sign}{h}h {m}m"),
    }
}

/// Time until the next second (seconds shown) or minute boundary.
pub fn next_redraw(now: DateTime<Utc>, opts: ClockOpts) -> Duration {
    let nanos = u64::from(now.timestamp_subsec_nanos() % 1_000_000_000);
    let into_unit = if opts.seconds {
        nanos
    } else {
        u64::from(now.timestamp().rem_euclid(60) as u32) * 1_000_000_000 + nanos
    };
    let unit = if opts.seconds { 1 } else { 60 } * 1_000_000_000u64;
    Duration::from_nanos(unit - into_unit.min(unit - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use chrono_tz::{Asia, Australia, Europe, Pacific, US};

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }
    const O: ClockOpts = ClockOpts {
        hour24: true,
        seconds: false,
    };
    fn v(zone: Tz, local: Tz, now: DateTime<Utc>) -> ClockView {
        view(zone, "x", now, &local, O)
    }

    #[test]
    fn exact_instant_of_us_dst_start() {
        let ny = chrono_tz::America::New_York;
        // 2025-03-09 07:00 UTC is the switch from EST (UTC-5) to EDT (UTC-4).
        let before = v(ny, Tz::UTC, utc(2025, 3, 9, 6, 59, 0));
        assert_eq!(
            (before.time.as_str(), before.offset.as_str()),
            ("01:59", "-5h")
        );
        let after = v(ny, Tz::UTC, utc(2025, 3, 9, 7, 0, 0));
        assert_eq!(
            (after.time.as_str(), after.offset.as_str()),
            ("03:00", "-4h")
        );
    }

    #[test]
    fn us_dst_start_and_end_vs_london() {
        let ny = chrono_tz::America::New_York;
        // Before US DST (2025-03-09) and before UK DST (03-30): 5h behind London.
        assert_eq!(
            v(ny, Europe::London, utc(2025, 3, 5, 12, 0, 0)).offset,
            "-5h"
        );
        // US switched, UK not yet: 4h behind.
        assert_eq!(
            v(ny, Europe::London, utc(2025, 3, 15, 12, 0, 0)).offset,
            "-4h"
        );
        // Both on DST: back to 5h.
        assert_eq!(
            v(ny, Europe::London, utc(2025, 4, 15, 12, 0, 0)).offset,
            "-5h"
        );
        // UK ended 10-26, US ends 11-02: 4h in between.
        assert_eq!(
            v(ny, Europe::London, utc(2025, 10, 30, 12, 0, 0)).offset,
            "-4h"
        );
        assert_eq!(
            v(ny, Europe::London, utc(2025, 11, 5, 12, 0, 0)).offset,
            "-5h"
        );
        assert_eq!(
            v(ny, Europe::London, utc(2025, 3, 15, 12, 0, 0)).time,
            "08:00"
        );
    }

    #[test]
    fn uk_dst_from_kolkata() {
        assert_eq!(
            v(Europe::London, Asia::Kolkata, utc(2025, 1, 15, 12, 0, 0)).offset,
            "-5h 30m"
        );
        assert_eq!(
            v(Europe::London, Asia::Kolkata, utc(2025, 7, 15, 12, 0, 0)).offset,
            "-4h 30m"
        );
    }

    #[test]
    fn fractional_offsets() {
        let now = utc(2025, 1, 15, 12, 0, 0);
        assert_eq!(v(Asia::Kolkata, Europe::London, now).offset, "+5h 30m");
        assert_eq!(v(Asia::Kathmandu, Europe::London, now).offset, "+5h 45m");
        assert_eq!(v(Asia::Kathmandu, Asia::Kolkata, now).offset, "+15m");
        assert_eq!(v(Asia::Kolkata, Asia::Kathmandu, now).offset, "-15m");
        // Adelaide is UTC+10:30 in January (DST).
        assert_eq!(
            v(Australia::Adelaide, Europe::London, now).offset,
            "+10h 30m"
        );
        assert_eq!(v(Australia::Adelaide, Asia::Kolkata, now).offset, "+5h");
        assert_eq!(v(Asia::Kolkata, Europe::London, now).time, "17:30");
    }

    #[test]
    fn same_time_text() {
        let r = v(Europe::London, Europe::London, utc(2025, 6, 1, 0, 0, 0));
        assert_eq!(r.offset, "same time");
        assert_eq!(r.day, Day::Same);
        // A different ID with identical rules is still "same time".
        assert_eq!(
            v(Asia::Kolkata, Asia::Calcutta, utc(2025, 6, 1, 0, 0, 0)).offset,
            "same time"
        );
    }

    #[test]
    fn day_markers() {
        // 2025-11-28 20:00 UTC: Auckland is 09:00 on the 29th, Honolulu 10:00 on the 28th.
        let now = utc(2025, 11, 28, 20, 0, 0);
        let kolkata = Asia::Kolkata;
        let r = v(Pacific::Auckland, Europe::London, now);
        assert_eq!((r.day, r.date.as_str()), (Day::Tomorrow, "Sat 29 Nov"));
        assert_eq!(v(Pacific::Honolulu, Europe::London, now).day, Day::Same);
        // Later: Honolulu still the 28th while London/Kolkata are on the 29th.
        let late = utc(2025, 11, 29, 8, 0, 0);
        assert_eq!(v(Pacific::Honolulu, kolkata, late).day, Day::Yesterday);
        assert_eq!(v(Pacific::Honolulu, kolkata, late).date, "Fri 28 Nov");
        assert_eq!(
            v(Pacific::Auckland, Pacific::Honolulu, late).day,
            Day::Tomorrow
        );
        assert_eq!(v(US::Hawaii, Pacific::Auckland, late).day, Day::Yesterday);
    }

    #[test]
    fn formats() {
        let local = FixedOffset::east_opt(0).unwrap();
        let now = utc(2025, 11, 28, 14, 5, 9);
        let f = |hour24, seconds| {
            view(
                Europe::London,
                "L",
                now,
                &local,
                ClockOpts { hour24, seconds },
            )
        };
        assert_eq!(f(true, false).time, "14:05");
        assert_eq!(f(true, true).time, "14:05:09");
        assert_eq!(f(false, false).time, "2:05 PM");
        assert_eq!(f(false, true).time, "2:05:09 PM");
        assert_eq!(f(false, false).date, "Fri 28 Nov");
        let am = view(
            Europe::London,
            "L",
            utc(2025, 11, 28, 0, 7, 0),
            &local,
            ClockOpts {
                hour24: false,
                seconds: false,
            },
        );
        assert_eq!(am.time, "12:07 AM");
        assert_eq!(f(true, false).label, "L");
    }

    #[test]
    fn redraw_boundaries() {
        let s = ClockOpts {
            hour24: true,
            seconds: true,
        };
        let t = utc(2025, 1, 1, 10, 0, 30) + chrono::Duration::milliseconds(250);
        assert_eq!(next_redraw(t, s), Duration::from_millis(750));
        assert_eq!(next_redraw(t, O), Duration::from_millis(29_750));
        // Exactly on a boundary waits a full unit.
        assert_eq!(
            next_redraw(utc(2025, 1, 1, 10, 0, 0), s),
            Duration::from_secs(1)
        );
        assert_eq!(
            next_redraw(utc(2025, 1, 1, 10, 0, 0), O),
            Duration::from_secs(60)
        );
        assert_eq!(
            next_redraw(utc(2025, 1, 1, 10, 0, 59), O),
            Duration::from_secs(1)
        );
    }
}
