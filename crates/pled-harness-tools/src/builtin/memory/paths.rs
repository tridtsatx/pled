//! The global store follows the config file. Older Windows tools used the Unix layout.

use std::path::Path;

use pled_harness_config::Paths;

pub(super) fn config_dir(paths: &Paths) -> &Path {
    paths.config_file.parent().unwrap_or_else(|| Path::new(""))
}

#[cfg(any(windows, test))]
fn legacy_dir(
    home: Option<&Path>,
    xdg: Option<&Path>,
    overridden: bool,
) -> Option<std::path::PathBuf> {
    if overridden {
        return None;
    }
    xdg.map(|dir| dir.join("pled"))
        .or_else(|| home.map(|dir| dir.join(".config/pled")))
}

#[cfg(windows)]
pub(super) fn migrate_windows(global: &Path) {
    // Explicit stores (including test profiles) must never import another profile's data.
    if global != config_dir(&Paths::discover()) {
        return;
    }
    let overridden = ["PLED_HOME", "PLED_CONFIG"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute());
    if let Some(old) = legacy_dir(std::env::home_dir().as_deref(), xdg.as_deref(), overridden)
        && pled_harness_types::path_key_of(&old, true)
            != pled_harness_types::path_key_of(global, true)
        && let Err(e) = migrate(&old, global)
    {
        log::warn!(
            "memory migration from {} to {} failed; legacy data retained: {e}",
            old.display(),
            global.display()
        );
    }
}

#[cfg(any(windows, test))]
fn migrate(old: &Path, global: &Path) -> Result<(), pled_harness_memory::MemoryError> {
    use pled_harness_memory::global_db_path;
    use rusqlite::{Connection, DatabaseName, OpenFlags};
    use std::fs;

    let source = global_db_path(old);
    if !source.try_exists()? {
        return Ok(());
    }
    let dest = global_db_path(global);
    if dest.try_exists()? {
        log::warn!(
            "both memory databases exist; using {}, leaving {} untouched",
            dest.display(),
            source.display()
        );
        return Ok(());
    }
    let sidecars = |dir: &Path| -> std::io::Result<bool> {
        for name in ["memory.db-wal", "memory.db-shm", "memory.db-journal"] {
            if dir.join(name).try_exists()? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if sidecars(global)? {
        return Err(std::io::Error::other("destination has orphaned SQLite sidecars").into());
    }
    // A raw copy or rename can strand committed WAL rows. Stage a consistent
    // snapshot on the destination volume and publish only if nobody beat us.
    fs::create_dir_all(global)?;
    let staged = tempfile::NamedTempFile::new_in(global)?;
    let db = Connection::open_with_flags(
        &source,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.backup(DatabaseName::Main, staged.path(), None)?;
    drop(db);
    staged.as_file().sync_all()?;
    staged.persist_noclobber(&dest).map_err(|e| e.error)?;

    // Never detach a live DB from its journals or overwrite an earlier backup.
    let backup = old.join("memory.db.migrated");
    if sidecars(old)? || backup.try_exists()? {
        log::warn!(
            "migrated memory to {}; retaining legacy database at {}",
            dest.display(),
            source.display()
        );
    } else {
        fs::create_dir(&backup)?;
        fs::rename(&source, global_db_path(&backup))?;
        log::info!(
            "migrated memory to {}; backup at {}",
            dest.display(),
            backup.display()
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod paths_tests;
