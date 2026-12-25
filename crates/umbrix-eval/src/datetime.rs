//! Calendar arithmetic, formatting and the system's time zone. Moments are always
//! milliseconds since 1970 in UTC; local time only appears when reading or writing them.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parts {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

const DAY: i64 = 86_400;
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const WEEKDAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];

/// Days since 1970-01-01 (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Parts {
    pub fn from_secs(secs: i64) -> Self {
        let z = secs.div_euclid(DAY) + 719_468;
        let rem = secs.rem_euclid(DAY);
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Self {
            year: yoe + era * 400 + i64::from(month <= 2),
            month,
            day: doy - (153 * mp + 2) / 5 + 1,
            hour: rem / 3600,
            minute: rem % 3600 / 60,
            second: rem % 60,
        }
    }

    pub fn to_secs(self) -> i64 {
        days_from_civil(self.year, self.month, self.day) * DAY
            + self.hour * 3600
            + self.minute * 60
            + self.second
    }

    /// 1 is Monday and 7 is Sunday.
    pub fn weekday(self) -> i64 {
        (days_from_civil(self.year, self.month, self.day) + 3).rem_euclid(7) + 1
    }

    pub fn check(self) -> Result<Self, String> {
        let valid = (-9999..=9999).contains(&self.year)
            && (1..=12).contains(&self.month)
            && (1..=days_in_month(self.year, self.month)).contains(&self.day)
            && (0..24).contains(&self.hour)
            && (0..60).contains(&self.minute)
            && (0..60).contains(&self.second);
        if valid {
            Ok(self)
        } else {
            Err(format!(
                "Fecha u hora inexistente: {:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                self.year, self.month, self.day, self.hour, self.minute, self.second
            ))
        }
    }
}

/// Seconds that local time is ahead of UTC at the given moment.
fn local_offset(secs: i64) -> i64 {
    system::local_parts(secs).map_or(0, |p| p.to_secs() - secs)
}

pub fn split(ms: i64, utc: bool) -> Parts {
    let secs = ms.div_euclid(1000);
    Parts::from_secs(if utc { secs } else { secs + local_offset(secs) })
}

pub fn join(parts: Parts, utc: bool) -> i64 {
    let wall = parts.to_secs();
    let secs = if utc {
        wall
    } else {
        // The offset depends on the moment being computed: refine a first estimate.
        let guess = wall - local_offset(wall);
        let refined = wall - local_offset(guess);
        if refined + local_offset(refined) == wall {
            refined
        } else {
            // The clocks jump over this time (some countries do it at midnight): take
            // the moment right after the jump, which keeps the same day.
            refined.max(guess)
        }
    };
    secs * 1000
}

/// Writes a moment following a pattern such as `DD/MM/YYYY HH:mm:ss`. `MMMM` and `dddd`
/// are the names of the month and the weekday; `AAAA` is accepted for the year.
pub fn format(ms: i64, pattern: &str, utc: bool) -> String {
    let p = split(ms, utc);
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let fields = [
            ("YYYY", format!("{:04}", p.year)),
            ("AAAA", format!("{:04}", p.year)),
            ("MMMM", MONTHS[(p.month - 1) as usize].to_string()),
            ("MM", format!("{:02}", p.month)),
            ("DD", format!("{:02}", p.day)),
            ("dddd", WEEKDAYS[(p.weekday() - 1) as usize].to_string()),
            ("HH", format!("{:02}", p.hour)),
            ("mm", format!("{:02}", p.minute)),
            ("ss", format!("{:02}", p.second)),
        ];
        if let Some((mark, value)) = fields.iter().find(|(mark, _)| rest.starts_with(mark)) {
            out.push_str(value);
            rest = &rest[mark.len()..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Reads `2026-12-25`, `25/12/2026` and both followed by a time (`T14:30`, ` 14:30:05`),
/// which may end in `Z` or an offset like `-03:00`. Without one, it is local time.
pub fn parse(text: &str) -> Result<i64, String> {
    let fail = || format!("No se pudo leer la fecha '{}' (usa AAAA-MM-DD HH:mm:ss)", text);
    let number = |s: &str| -> Result<i64, String> {
        if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(fail());
        }
        s.parse().map_err(|_| fail())
    };
    let clean = text.trim();
    let (date, time) = match clean.split_once(['T', ' ']) {
        Some((d, t)) => (d, t.trim()),
        None => (clean, ""),
    };
    let (year, month, day) = if let [y, m, d] = date.split('-').collect::<Vec<_>>()[..] {
        (number(y)?, number(m)?, number(d)?)
    } else if let [d, m, y] = date.split('/').collect::<Vec<_>>()[..] {
        (number(y)?, number(m)?, number(d)?)
    } else {
        return Err(fail());
    };

    let mut offset = None;
    let mut clock = time;
    if let Some(t) = clock.strip_suffix(['Z', 'z']) {
        offset = Some(0);
        clock = t;
    } else if let Some(at) = clock.rfind(['+', '-']) {
        let (h, m) = clock[at + 1..].split_once(':').ok_or_else(fail)?;
        let secs = number(h)? * 3600 + number(m)? * 60;
        offset = Some(if clock[at..].starts_with('-') { -secs } else { secs });
        clock = &clock[..at];
    }
    let mut millis = 0;
    if let Some((whole, fraction)) = clock.split_once('.') {
        let digits: String = fraction.chars().chain("000".chars()).take(3).collect();
        millis = number(&digits)?;
        clock = whole;
    }
    let fields: Vec<&str> = if clock.is_empty() {
        vec!["0", "0"]
    } else {
        clock.split(':').collect()
    };
    let (hour, minute, second) = match fields[..] {
        [h, m] => (number(h)?, number(m)?, 0),
        [h, m, s] => (number(h)?, number(m)?, number(s)?),
        _ => return Err(fail()),
    };
    let parts = Parts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
    .check()?;
    Ok(match offset {
        Some(secs) => join(parts, true) - secs * 1000,
        None => join(parts, false),
    } + millis)
}

#[cfg(any(unix, windows))]
mod system {
    use super::Parts;
    use std::ffi::c_int;

    /// Beginning of C's `struct tm`, with room for the fields each system appends.
    #[repr(C, align(8))]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        reserved: [c_int; 18],
    }

    #[cfg(unix)]
    unsafe fn convert(secs: i64, out: *mut Tm) -> bool {
        use std::ffi::c_long;
        extern "C" {
            fn tzset();
            fn localtime_r(time: *const c_long, out: *mut Tm) -> *mut Tm;
        }
        tzset();
        !localtime_r(&(secs as c_long), out).is_null()
    }

    #[cfg(windows)]
    unsafe fn convert(secs: i64, out: *mut Tm) -> bool {
        extern "C" {
            fn _localtime64_s(out: *mut Tm, time: *const i64) -> c_int;
        }
        _localtime64_s(out, &secs) == 0
    }

    pub fn local_parts(secs: i64) -> Option<Parts> {
        // SAFETY: `Tm` is at least as large and aligned as the platform's `struct tm`,
        // zero is a valid value for all its fields and the call only writes inside it.
        let tm = unsafe {
            let mut tm: Tm = std::mem::zeroed();
            if !convert(secs, &mut tm) {
                return None;
            }
            tm
        };
        let _ = tm.reserved;
        Some(Parts {
            year: i64::from(tm.year) + 1900,
            month: i64::from(tm.mon) + 1,
            day: tm.mday.into(),
            hour: tm.hour.into(),
            minute: tm.min.into(),
            second: tm.sec.into(),
        })
    }
}

#[cfg(not(any(unix, windows)))]
mod system {
    pub fn local_parts(_secs: i64) -> Option<super::Parts> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_through_the_calendar() {
        for secs in [0, -1, 951_782_400, 1_798_156_800, 4_107_542_399, -62_135_596_800] {
            assert_eq!(Parts::from_secs(secs).to_secs(), secs);
        }
        let leap = Parts::from_secs(951_782_400); // 2000-02-29
        assert_eq!((leap.month, leap.day, leap.weekday()), (2, 29, 2));
    }

    #[test]
    fn reads_and_writes_the_usual_formats() {
        let ms = parse("2026-12-25T14:05:09Z").unwrap();
        assert_eq!(ms, 1_798_207_509_000);
        assert_eq!(parse("25/12/2026 11:05:09-03:00").unwrap(), ms);
        assert_eq!(parse("2026-12-25 14:05:09.25Z").unwrap(), ms + 250);
        assert_eq!(
            format(ms, "dddd DD de MMMM de AAAA, HH:mm:ss (MM)", true),
            "viernes 25 de diciembre de 2026, 14:05:09 (12)"
        );
        for bad in ["", "hola", "2026-02-30", "2026-13-01", "2026-1", "2026-01-01 25:00", "1/2"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn local_time_is_reversible() {
        let ms = 1_798_207_509_000;
        assert_eq!(join(split(ms, false), false), ms);
        let text = format(ms, "YYYY-MM-DD HH:mm:ss", false);
        assert_eq!(parse(&text).unwrap(), ms);
    }
}
