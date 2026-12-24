//! Dates the way the lists write them. All times are milliseconds since 1970.

use rune::LocalTime;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Days since 1970-01-01 of a calendar date (proleptic Gregorian)
fn day_number(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn local_day(t: &LocalTime) -> i64 {
    day_number(t.year.into(), t.month.into(), t.day.into())
}

/// SQLite's 'YYYY-MM-DD HH:MM:SS' or an ISO time. `utc` for columns filled by
/// `datetime('now')`; otherwise the text is local time.
pub fn parse_sql_date(s: &str, utc: bool) -> Option<i64> {
    let s = s.trim();
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (h, m) = (num(11, 13).unwrap_or(0), num(14, 16).unwrap_or(0));
    let sec = num(17, 19).unwrap_or(0);
    let ms = ((day_number(year, month, day) * 24 + h) * 60 + m) * 60_000 + sec * 1000;
    let zone = s.get(19..).unwrap_or("").trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if utc && zone.is_empty() || zone.eq_ignore_ascii_case("z") {
        return Some(ms);
    }
    if let Some(sign) = zone.chars().next().filter(|c| matches!(c, '+' | '-')) {
        let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
        let (oh, om) = (digits.get(0..2)?.parse::<i64>().ok()?, digits.get(2..4).map_or(Some(0), |m| m.parse().ok())?);
        let offset = (oh * 60 + om) * 60_000;
        return Some(if sign == '-' { ms + offset } else { ms - offset });
    }
    // Local time: take off the zone's offset at that moment
    let offset = |at: i64| i64::from(LocalTime::at(at).offset) * 1000;
    Some(ms - offset(ms - offset(ms)))
}

/// "Dec 3, 2025"
pub fn long_date(ms: i64) -> String {
    let t = LocalTime::at(ms);
    format!("{} {}, {}", MONTHS[t.month as usize - 1], t.day, t.year)
}

/// "Dec 3"
pub fn short_date(ms: i64) -> String {
    let t = LocalTime::at(ms);
    format!("{} {}", MONTHS[t.month as usize - 1], t.day)
}

/// "Today" / "Yesterday" / "Monday" / "Mon, Oct 20" / "Oct 20, 2025"
pub fn day_label(ms: i64, now: i64) -> String {
    let (d, n) = (LocalTime::at(ms), LocalTime::at(now));
    let day = local_day(&d);
    let weekday = DAYS[(day + 4).rem_euclid(7) as usize];
    match local_day(&n) - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => weekday.into(),
        _ if d.year == n.year => format!("{}, {} {}", &weekday[..3], MONTHS[d.month as usize - 1], d.day),
        _ => long_date(ms),
    }
}

/// "just now", "5 min ago", "3 days ago", or a date
pub fn relative_age(ms: i64, now: i64) -> String {
    let round = |a: i64, b: i64| (a as f64 / b as f64).round() as i64;
    let secs = round(now - ms, 1000);
    let mins = round(secs, 60);
    let hours = round(mins, 60);
    let days = round(hours, 24);
    if secs < 45 {
        "just now".into()
    } else if mins < 60 {
        format!("{mins} min ago")
    } else if hours < 24 {
        format!("{hours} h ago")
    } else if days == 1 {
        "yesterday".into()
    } else if days < 30 {
        format!("{days} days ago")
    } else {
        long_date(ms)
    }
}

/// "09:41 AM"
pub fn clock(ms: i64) -> String {
    let t = LocalTime::at(ms);
    let (h, half) = (t.hour % 12, if t.hour < 12 { "AM" } else { "PM" });
    format!("{:02}:{:02} {half}", if h == 0 { 12 } else { h }, t.minute)
}

/// "12/3/2026, 9:41:05 AM"
pub fn date_time(ms: i64) -> String {
    let t = LocalTime::at(ms);
    let (h, half) = (t.hour % 12, if t.hour < 12 { "AM" } else { "PM" });
    let h = if h == 0 { 12 } else { h };
    format!("{}/{}/{}, {h}:{:02}:{:02} {half}", t.month, t.day, t.year, t.minute, t.second)
}

/// Whether both moments are on the same local day
pub fn same_day(a: i64, b: i64) -> bool {
    local_day(&LocalTime::at(a)) == local_day(&LocalTime::at(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: i64 = 86_400_000;
    const NOON: i64 = 1_798_027_200_000; // 2026-12-23T12:00Z, a Wednesday

    #[test]
    fn sql_dates() {
        assert_eq!(parse_sql_date("2026-12-23 12:00:00", true), Some(NOON));
        assert_eq!(parse_sql_date("2026-12-23T12:00:00Z", false), Some(NOON));
        assert_eq!(parse_sql_date("2026-12-23T12:00:00.250+07:00", true), Some(NOON - 7 * 3_600_000));
        assert_eq!(parse_sql_date("1970-01-01", true), Some(0));
        assert_eq!(parse_sql_date("nope", true), None);
        // Local text and local fields agree whatever zone this runs in
        let t = LocalTime::at(parse_sql_date("2026-07-01 08:30:00", false).unwrap());
        assert_eq!((t.month, t.day, t.hour, t.minute), (7, 1, 8, 30));
    }

    #[test]
    fn labels() {
        assert_eq!(day_label(NOON, NOON), "Today");
        assert_eq!(day_label(NOON - DAY_MS, NOON), "Yesterday");
        assert_eq!(day_label(NOON - 2 * DAY_MS, NOON), "Monday");
        assert_eq!(day_label(NOON - 10 * DAY_MS, NOON), "Sun, Dec 13");
        assert_eq!(day_label(NOON - 400 * DAY_MS, NOON), "Nov 18, 2025");
    }

    #[test]
    fn ages() {
        assert_eq!(relative_age(NOON - 10_000, NOON), "just now");
        assert_eq!(relative_age(NOON - 240_000, NOON), "4 min ago");
        assert_eq!(relative_age(NOON - 5 * 3_600_000, NOON), "5 h ago");
        assert_eq!(relative_age(NOON - DAY_MS, NOON), "yesterday");
        assert_eq!(relative_age(NOON - 5 * DAY_MS, NOON), "5 days ago");
    }
}
