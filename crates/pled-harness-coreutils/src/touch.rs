//! `touch [-a] [-m] [-c] [-t STAMP | -d DATE | -r FILE] FILE...`: create missing files and
//! set their access and modification times (both, unless `-a` or `-m` picks one).

use std::fs::{self, FileTimes};
use std::path::Path;
use std::time::SystemTime;

use crate::args::{Flag, parse, sw, val};
use crate::io::{reason, resolve};
use crate::platform;
use crate::timespec::{parse_date, parse_stamp};
use crate::{UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "touch_tests.rs"]
mod touch_tests;

pub fn touch(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    const SPEC: &[Flag] = &[
        sw("a", 'a', ""),
        sw("m", 'm', ""),
        sw("c", 'c', "no-create"),
        val("t", 't', ""),
        val("d", 'd', "date"),
        val("r", 'r', "reference"),
    ];
    let p = parse(args, SPEC, false)?;
    if p.operands.is_empty() {
        return Err(UtilError::usage("missing file operand"));
    }
    let sources = ["t", "d", "r"].iter().filter(|id| p.has(id)).count();
    if sources > 1 {
        return Err(UtilError::usage(
            "cannot specify times from more than one source",
        ));
    }
    let now = SystemTime::now();
    // (access, modification); a reference file gives each its own.
    let (atime, mtime) = if let Some(reference) = p.get("r") {
        let meta = fs::metadata(resolve(cwd, reference)).map_err(|e| {
            UtilError::failed(format!(
                "failed to get attributes of '{reference}': {}",
                reason(&e)
            ))
        })?;
        (
            meta.accessed().unwrap_or(now),
            meta.modified().unwrap_or(now),
        )
    } else if let Some(stamp) = p.get("t") {
        let t = parse_stamp(stamp)?;
        (t, t)
    } else if let Some(date) = p.get("d") {
        let t = parse_date(date, now)?;
        (t, t)
    } else {
        (now, now)
    };
    let (only_a, only_m) = (p.has("a") && !p.has("m"), p.has("m") && !p.has("a"));
    let mut times = FileTimes::new();
    if !only_m {
        times = times.set_accessed(atime);
    }
    if !only_a {
        times = times.set_modified(mtime);
    }

    let mut errors = Vec::new();
    for name in &p.operands {
        let path = resolve(cwd, name);
        if !path.exists() {
            if p.has("c") {
                continue;
            }
            if let Err(e) = fs::File::create(&path) {
                errors.push(format!("cannot touch '{name}': {}", reason(&e)));
                continue;
            }
        }
        match platform::open_for_times(&path).and_then(|f| f.set_times(times)) {
            Ok(()) => {}
            Err(e) => errors.push(format!("setting times of '{name}': {}", reason(&e))),
        }
    }
    if errors.is_empty() {
        Ok(UtilOutput::ok(""))
    } else {
        Err(UtilError::failed(errors.join("\n")))
    }
}
