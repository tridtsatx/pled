//! `find [-H] [-L] [-P] [START...] [EXPRESSION]`.
//!
//! Expression: `-maxdepth N -mindepth N -depth -type f|d|l -name PAT -iname PAT -path PAT
//! -size [+-]N[c] -newer FILE -empty -mtime/-mmin/-atime/-amin [+-]N -print -print0 -delete
//! -prune`, combined with `!`/`-not`, `-a`, `-o` and `( )` ([`crate::find_expr`]).
//! Output paths use forward slashes and are prefixed with the START operand as given
//! (`src/x.rs`, `./a`). `-name` matches the final component, case-sensitively (`-iname`
//! ignores case); on a case-insensitive file system `-name` still uses the case as typed,
//! like GNU find. `-delete` removes files and empty directories (never the START `.`).
//! Not supported (an explicit error): `-exec`, `-ok`, `-regex`, `-perm`, `-user`.

use std::path::Path;
use std::time::SystemTime;

use crate::find_expr::{Action, Cmp, Expr, FileKind, Global, Stamp, Test, parse};
use crate::platform::join_display;
use crate::ui::FilePrinter;
use crate::{UtilError, UtilResult};

#[cfg(test)]
#[path = "find_tests.rs"]
mod find_tests;

const MAX_WALK_ENTRIES: usize = 100_000;
const MAX_WALK_DEPTH: usize = 256;

fn glob_match(pattern: &str, text: &str, fold: bool) -> bool {
    let (pattern, text) = if fold {
        (pattern.to_lowercase(), text.to_lowercase())
    } else {
        (pattern.to_string(), text.to_string())
    };
    match globset::GlobBuilder::new(&pattern)
        .literal_separator(true)
        .build()
    {
        Ok(glob) => glob.compile_matcher().is_match(text),
        Err(_) => pattern == text,
    }
}

/// One file being visited.
struct Entry<'a> {
    path: &'a Path,
    shown: &'a str,
    name: &'a str,
    meta: &'a std::fs::Metadata,
}

/// State of one run.
struct Walk {
    global: Global,
    now: SystemTime,
    printer: FilePrinter,
    errors: Vec<String>,
    visited: usize,
    truncated: bool,
}

/// Whole `unit_secs` units between `stamp` and `now`, rounded down (a future stamp is
/// negative), the quantity `-mtime N` and friends compare.
fn age_units(
    meta: &std::fs::Metadata,
    stamp: Stamp,
    unit_secs: i64,
    now: SystemTime,
) -> Option<i64> {
    let then = match stamp {
        Stamp::Modified => meta.modified(),
        Stamp::Accessed => meta.accessed(),
    }
    .ok()?;
    let secs = match now.duration_since(then) {
        Ok(d) => i64::try_from(d.as_secs()).ok()?,
        Err(e) => {
            let d = e.duration();
            -i64::try_from(d.as_secs()).ok()? - i64::from(d.subsec_nanos() > 0)
        }
    };
    Some(secs.div_euclid(unit_secs))
}

fn test_matches(test: &Test, e: &Entry<'_>, now: SystemTime) -> bool {
    match test {
        Test::Name(pattern, fold) => glob_match(pattern, e.name, *fold),
        Test::Path(pattern) => glob_match(pattern, e.shown, false),
        Test::Kind(kind) => match kind {
            FileKind::File => e.meta.is_file(),
            FileKind::Dir => e.meta.is_dir(),
            FileKind::Link => e.meta.file_type().is_symlink(),
        },
        // GNU find rounds up to 1K blocks unless the value ends in `c` (bytes).
        Test::Size(n, sign, bytes) => {
            let raw = e.meta.len();
            let actual = if *bytes { raw } else { raw.div_ceil(1024) };
            match sign {
                Some('+') => actual > *n,
                Some('-') => actual < *n,
                _ => actual == *n,
            }
        }
        Test::Newer(then) => e.meta.modified().map(|m| m > *then).unwrap_or(false),
        Test::Empty => {
            if e.meta.is_dir() {
                std::fs::read_dir(e.path)
                    .map(|mut d| d.next().is_none())
                    .unwrap_or(false)
            } else {
                e.meta.len() == 0
            }
        }
        Test::Age {
            stamp,
            unit_secs,
            cmp,
            n,
        } => age_units(e.meta, *stamp, *unit_secs, now).is_some_and(|units| match cmp {
            Cmp::Greater => units > *n,
            Cmp::Less => units < *n,
            Cmp::Equal => units == *n,
        }),
    }
}

impl Walk {
    fn eval(&mut self, expr: &Expr, e: &Entry<'_>, prune: &mut bool) -> bool {
        match expr {
            Expr::True => true,
            Expr::Test(test) => test_matches(test, e, self.now),
            Expr::Not(inner) => !self.eval(inner, e, prune),
            Expr::And(a, b) => self.eval(a, e, prune) && self.eval(b, e, prune),
            Expr::Or(a, b) => self.eval(a, e, prune) || self.eval(b, e, prune),
            Expr::Action(Action::Print) => {
                self.printer.push(e.shown, '\n');
                true
            }
            Expr::Action(Action::Print0) => {
                self.printer.push(e.shown, '\0');
                true
            }
            Expr::Action(Action::Prune) => {
                *prune = true;
                true
            }
            Expr::Action(Action::Delete) => self.delete(e),
        }
    }

    fn delete(&mut self, e: &Entry<'_>) -> bool {
        // The START `.` stays (GNU find skips it too); a file system root never goes.
        if e.shown == "." || e.path.parent().is_none() {
            return true;
        }
        let result = if e.meta.is_dir() {
            std::fs::remove_dir(e.path)
        } else {
            crate::fileops::remove(e.path, false, true).map(|_| ())
        };
        match result {
            Ok(()) => true,
            Err(err) => {
                let reason = crate::io::io_error(e.shown, &err);
                self.errors.push(format!("cannot delete {reason}"));
                false
            }
        }
    }

    fn visit(&mut self, expr: &Expr, path: &Path, shown: &str, depth: usize) {
        if depth > MAX_WALK_DEPTH || self.visited >= MAX_WALK_ENTRIES {
            self.truncated = true;
            return;
        }
        self.visited += 1;
        let meta = if self.global.follow {
            std::fs::metadata(path)
        } else {
            std::fs::symlink_metadata(path)
        };
        let Ok(meta) = meta else {
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| shown.to_string());
        let entry = Entry {
            path,
            shown,
            name: &name,
            meta: &meta,
        };
        let in_range = depth >= self.global.min_depth;
        let mut prune = false;
        if !self.global.depth_first && in_range {
            self.eval(expr, &entry, &mut prune);
        }
        let descend =
            meta.is_dir() && !prune && !self.global.max_depth.is_some_and(|max| depth >= max);
        if descend && let Ok(read_dir) = std::fs::read_dir(path) {
            let mut children: Vec<String> = read_dir
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            crate::platform::sort_names(&mut children);
            for child in children {
                let child_shown = join_display(shown, &child);
                self.visit(expr, &path.join(&child), &child_shown, depth + 1);
            }
        }
        if self.global.depth_first && in_range {
            self.eval(expr, &entry, &mut prune);
        }
    }
}

/// `find`: walk directories and print (or delete) matching paths.
pub fn find(args: &[String], _stdin: Option<&[u8]>, cwd: &Path) -> UtilResult {
    // START operands run up to the first word that begins the expression.
    let split = args
        .iter()
        .position(|a| a.starts_with('-') || a == "!" || a == "(" || a == ")")
        .unwrap_or(args.len());
    let (starts, tokens) = args.split_at(split);
    let (expr, global) = parse(tokens, cwd)?;
    let mut walk = Walk {
        global,
        now: SystemTime::now(),
        printer: FilePrinter::new(),
        errors: Vec::new(),
        visited: 0,
        truncated: false,
    };
    let dot = [".".to_string()];
    let starts = if starts.is_empty() { &dot[..] } else { starts };
    for start in starts {
        let path = if Path::new(start).is_absolute() {
            std::path::PathBuf::from(start)
        } else {
            cwd.join(start)
        };
        if let Err(e) = std::fs::metadata(&path) {
            return Err(UtilError::failed(
                crate::io::io_error(start, &e).to_string(),
            ));
        }
        walk.visit(&expr, &path, start, 0);
    }
    let mut out = walk.printer.into_output();
    if walk.truncated {
        out.truncated = true;
        out.stderr.push_str("find: directory walk limit reached\n");
    }
    for error in walk.errors {
        out.stderr.push_str(&format!("find: {error}\n"));
        out.code = 1;
    }
    Ok(out)
}
