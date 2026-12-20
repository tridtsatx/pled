//! A read-only connection for reads too long to run on the writer thread —
//! the session search. Everything else stays on the single writer; a search
//! there would sit inside a group-commit batch and hold up every turn's
//! persistence behind it.
//!
//! WAL lets this connection read the last committed state while the writer
//! goes on. It opens on first use (a daemon that never searches never holds
//! it) and lives as long as the store. Reads take turns on it: one runs at a
//! time, each under a time budget ([`Reader::read`]), so the wait for it is
//! bounded too. Its busy timeout is the same budget: one read waits at most
//! that long for a lock and runs at most that long after — never the
//! writer's 5 s.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};

use crate::StoreError;

#[cfg(test)]
#[path = "reader_tests.rs"]
mod reader_tests;

/// SQLite virtual-machine steps between two budget checks: often enough to
/// stop within a millisecond or so, rare enough to cost nothing measurable.
const PROGRESS_STEPS: i32 = 1_000;

pub(crate) struct Reader {
    path: PathBuf,
    /// How long a read waits for a lock; set to the read budget.
    busy: Duration,
    conn: Mutex<Option<Connection>>,
}

/// How a budgeted read ended.
pub(crate) enum ReadOutcome<T> {
    Done(T),
    /// The budget ran out and SQLite interrupted the statement.
    OutOfTime,
}

impl Reader {
    pub(crate) fn new(path: PathBuf, busy: Duration) -> Self {
        Self {
            path,
            busy,
            conn: Mutex::new(None),
        }
    }

    fn open(&self) -> Result<Connection, StoreError> {
        let conn = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(self.busy)?;
        Ok(conn)
    }

    /// Run `f` on the reader connection; a statement still running after
    /// `budget` is interrupted. Blocking — callers run it on a blocking
    /// thread.
    pub(crate) fn read<T>(
        &self,
        budget: Duration,
        f: impl FnOnce(&Connection) -> Result<T, StoreError>,
    ) -> Result<ReadOutcome<T>, StoreError> {
        let mut slot = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let conn = match &mut *slot {
            Some(conn) => conn,
            empty => empty.insert(self.open()?),
        };
        let deadline = Instant::now() + budget;
        conn.progress_handler(PROGRESS_STEPS, Some(move || Instant::now() >= deadline))?;
        let result = f(conn);
        let clear = conn.progress_handler(PROGRESS_STEPS, None::<fn() -> bool>);
        match result {
            Ok(value) => {
                clear?;
                Ok(ReadOutcome::Done(value))
            }
            Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(error, _)))
                if error.code == rusqlite::ErrorCode::OperationInterrupted =>
            {
                clear?;
                Ok(ReadOutcome::OutOfTime)
            }
            Err(error) => Err(error),
        }
    }
}
