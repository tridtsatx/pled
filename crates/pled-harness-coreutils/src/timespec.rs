//! Time arguments of `touch`: `-t [[CC]YY]MMDDhhmm[.ss]` and a practical `-d` subset.

use std::time::{Duration, SystemTime};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

use crate::UtilError;
use crate::environ::{Zone, zone};

fn local_time(naive: NaiveDateTime, what: &str) -> Result<SystemTime, UtilError> {
    if let Zone::Fixed(offset) = zone()? {
        return offset
            .from_local_datetime(&naive)
            .earliest()
            .map(SystemTime::from)
            .ok_or_else(|| UtilError::usage(format!("invalid date format '{what}'")));
    }
    // A wall-clock time skipped by a DST change has no instant; one repeated takes the first.
    match Local.from_local_datetime(&naive).earliest() {
        Some(t) => Ok(SystemTime::from(t)),
        None => Err(UtilError::usage(format!("invalid date format '{what}'"))),
    }
}

/// `-t STAMP`: `[[CC]YY]MMDDhhmm[.ss]` in local time.
pub(crate) fn parse_stamp(text: &str) -> Result<SystemTime, UtilError> {
    let bad = || UtilError::usage(format!("invalid date format '{text}'"));
    let (main, secs) = match text.split_once('.') {
        Some((m, s)) => (m, s),
        None => (text, "00"),
    };
    if !main.bytes().all(|b| b.is_ascii_digit()) || secs.len() != 2 {
        return Err(bad());
    }
    let second: u32 = secs.parse().map_err(|_| bad())?;
    let num = |range: std::ops::Range<usize>| -> Result<u32, UtilError> {
        main.get(range).and_then(|s| s.parse().ok()).ok_or_else(bad)
    };
    // The last eight digits are MMDDhhmm; what precedes them is the year.
    let (year, rest) = match main.len() {
        8 => (
            match zone()? {
                Zone::System => Local::now().year(),
                Zone::Fixed(offset) => Utc::now().with_timezone(&offset).year(),
            },
            0,
        ),
        10 => {
            let yy = num(0..2)? as i32;
            (if yy >= 69 { 1900 + yy } else { 2000 + yy }, 2)
        }
        12 => (num(0..4)? as i32, 4),
        _ => return Err(bad()),
    };
    let date = NaiveDate::from_ymd_opt(year, num(rest..rest + 2)?, num(rest + 2..rest + 4)?)
        .ok_or_else(bad)?;
    // Second 60 is a leap second; the clock has no such instant, so it rolls over.
    let naive = date
        .and_hms_opt(
            num(rest + 4..rest + 6)?,
            num(rest + 6..rest + 8)?,
            second.min(59),
        )
        .ok_or_else(bad)?;
    local_time(naive, text)
}

/// `-d STRING`: `now`, `@EPOCHSECONDS`, `YYYY-MM-DD`, and date plus time (`T` or space,
/// optional seconds and fraction) in local time, UTC with `Z`, or with a `+HH[:MM]` offset.
pub(crate) fn parse_date(text: &str, now: SystemTime) -> Result<SystemTime, UtilError> {
    let bad = || UtilError::usage(format!("invalid date '{text}'"));
    let t = text.trim();
    if t == "now" {
        return Ok(now);
    }
    if let Some(secs) = t.strip_prefix('@') {
        let n: i64 = secs.parse().map_err(|_| bad())?;
        let delta = Duration::from_secs(n.unsigned_abs());
        return if n >= 0 {
            SystemTime::UNIX_EPOCH.checked_add(delta)
        } else {
            SystemTime::UNIX_EPOCH.checked_sub(delta)
        }
        .ok_or_else(bad);
    }
    const OFFSET: &[&str] = &[
        "%Y-%m-%dT%H:%M:%S%.f%#z",
        "%Y-%m-%d %H:%M:%S%.f%#z",
        "%Y-%m-%dT%H:%M%#z",
        "%Y-%m-%d %H:%M%#z",
    ];
    for format in OFFSET {
        if let Ok(parsed) = DateTime::parse_from_str(t, format) {
            return Ok(SystemTime::from(parsed));
        }
    }
    let (body, utc) = match t.strip_suffix('Z').or_else(|| t.strip_suffix(" UTC")) {
        Some(body) => (body, true),
        None => (t, false),
    };
    const NAIVE: &[&str] = &[
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y/%m/%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
        "%Y/%m/%d %H:%M",
    ];
    let naive = NAIVE
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(body, f).ok())
        .or_else(|| {
            ["%Y-%m-%d", "%Y/%m/%d"]
                .iter()
                .find_map(|f| NaiveDate::parse_from_str(body, f).ok())
                .and_then(|d| d.and_hms_opt(0, 0, 0))
        })
        .ok_or_else(bad)?;
    if utc {
        Ok(SystemTime::from(Utc.from_utc_datetime(&naive)))
    } else {
        local_time(naive, text)
    }
}
