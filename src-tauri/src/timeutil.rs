//! Zeit-Helfer ohne externe Crates: Epoch-Millisekunden <-> ISO 8601 (UTC).
//! Die Umrechnung Kalendertag <-> (Jahr, Monat, Tag) folgt Howard Hinnants
//! "chrono"-Algorithmen (days_from_civil / civil_from_days).

use std::time::{SystemTime, UNIX_EPOCH};

/// Aktuelle Zeit in Millisekunden seit 1970-01-01T00:00:00Z.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Formatiert Epoch-Millisekunden als `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn format_iso(ms: i64) -> String {
    let (total_seconds, millis) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (days, secs_of_day) = (total_seconds.div_euclid(86_400), total_seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Parst einen ISO-8601-Zeitstempel der Form `YYYY-MM-DDTHH:MM:SS[.mmm]Z`.
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let digits = |from: usize, to: usize| -> Option<i64> {
        let slice = s.get(from..to)?;
        if slice.bytes().any(|b| !b.is_ascii_digit()) {
            return None;
        }
        slice.parse().ok()
    };
    let year = digits(0, 4)?;
    let month = digits(5, 7)?;
    let day = digits(8, 10)?;
    let hour = digits(11, 13)?;
    let minute = digits(14, 16)?;
    let second = digits(17, 19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut millis = 0;
    let mut rest = &s[19..];
    if rest.starts_with('.') {
        let frac_len = rest[1..].bytes().take_while(|b| b.is_ascii_digit()).count();
        if frac_len == 0 {
            return None;
        }
        let frac = &rest[1..1 + frac_len.min(3)];
        let mut value: i64 = frac.parse().ok()?;
        for _ in frac_len.min(3)..3 {
            value *= 10;
        }
        millis = value;
        rest = &rest[1 + frac_len..];
    }
    if rest != "Z" {
        return None;
    }
    let days = days_from_civil(year, month as u32, day as u32);
    Some(days * 86_400_000 + (hour * 3600 + minute * 60 + second) * 1000 + millis)
}

/// Tage seit 1970-01-01 für ein Kalenderdatum (proleptisch gregorianisch).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let mp = ((m + 9) % 12) as i64; // März=0
    let doy = (153 * mp + 2) / 5 + d as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Inverse zu `days_from_civil`.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_epoch() {
        assert_eq!(format_iso(0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn formats_known_timestamp() {
        // 1_700_000_000 s = Dienstag, 14. November 2023 22:13:20 UTC
        assert_eq!(format_iso(1_700_000_000_000), "2023-11-14T22:13:20.000Z");
        assert_eq!(format_iso(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn handles_negative_values() {
        assert_eq!(format_iso(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn parses_round_trip() {
        for ms in [0i64, 1, 999, 1_700_000_000_000, 1_734_000_000_000, -86_400_000] {
            assert_eq!(parse_iso_ms(&format_iso(ms)), Some(ms), "round trip for {ms}");
        }
    }

    #[test]
    fn parses_fraction_lengths() {
        assert_eq!(parse_iso_ms("2023-11-14T22:13:20Z"), Some(1_700_000_000_000));
        assert_eq!(parse_iso_ms("2023-11-14T22:13:20.5Z"), Some(1_700_000_000_500));
        assert_eq!(parse_iso_ms("2023-11-14T22:13:20.123456Z"), Some(1_700_000_000_123));
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(parse_iso_ms(""), None);
        assert_eq!(parse_iso_ms("2023-11-14"), None);
        assert_eq!(parse_iso_ms("2023-13-14T22:13:20Z"), None);
        assert_eq!(parse_iso_ms("2023-11-14T22:13:20+01:00"), None);
        assert_eq!(parse_iso_ms("2023-11-14 22:13:20Z"), None);
        assert_eq!(parse_iso_ms("2023-11-14T22:13:2Z"), None);
    }

    #[test]
    fn leap_day_round_trips() {
        let ms = parse_iso_ms("2024-02-29T12:00:00.000Z").unwrap();
        assert_eq!(format_iso(ms), "2024-02-29T12:00:00.000Z");
    }

    #[test]
    fn now_is_plausible() {
        // 2026-01-01 .. 2100-01-01
        assert!((1_767_225_600_000..4_102_444_800_000).contains(&now_ms()));
    }
}
