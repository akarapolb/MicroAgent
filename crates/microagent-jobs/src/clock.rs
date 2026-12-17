//! Times as the library sees them: milliseconds since the Unix epoch, given by the host. The
//! library never reads a clock, so a test can move time as it likes.

pub const MINUTE: u64 = 60_000;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

/// A moment as a person reads it, in local time: `2026-12-24 09:00`.
pub fn when_text(ms: u64, utc_offset_minutes: i32) -> String {
    let local = ms as i64 + i64::from(utc_offset_minutes) * MINUTE as i64;
    let days = local.div_euclid(DAY as i64);
    let rest = local.rem_euclid(DAY as i64) as u64;
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rest / HOUR, rest % HOUR / MINUTE)
}

/// The local day a moment falls on, as a number of days since 1970-01-01.
pub fn local_day(ms: u64, utc_offset_minutes: i32) -> i64 {
    (ms as i64 + i64::from(utc_offset_minutes) * MINUTE as i64).div_euclid(DAY as i64)
}

/// Year, month and day of a day number (days since 1970-01-01), in the proleptic Gregorian calendar.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_a_person_would() {
        assert_eq!(when_text(0, 0), "1970-01-01 00:00");
        // 2026-12-17 02:00 UTC is 09:00 in Bangkok.
        assert_eq!(when_text(1_797_472_800_000, 420), "2026-12-17 09:00");
        assert_eq!(when_text(951_782_400_000, 0), "2000-02-29 00:00");
    }
}
