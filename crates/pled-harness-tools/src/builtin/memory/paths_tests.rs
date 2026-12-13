use super::*;
use pled_harness_memory::{Kind, MemoryStore, NewEntry, Scope};

#[test]
fn windows_uses_roaming_and_never_imports_into_an_override() {
    let profile = Path::new(r"C:\Users\Ada");
    let roaming = Path::new(r"C:\Users\Ada\AppData\Roaming").join("Pled");
    let mut paths = Paths::under(&roaming);
    assert_eq!(config_dir(&paths), roaming);
    assert_eq!(
        legacy_dir(Some(profile), None, false),
        Some(profile.join(".config/pled"))
    );
    let custom = Path::new(r"D:\Profiles\Work");
    paths = Paths::under(custom);
    assert_eq!(config_dir(&paths), custom);
    assert_eq!(legacy_dir(Some(profile), None, true), None);
    assert_eq!(
        legacy_dir(Some(profile), Some(custom), false),
        Some(custom.join("pled"))
    );
}

fn note(dir: &Path, text: &str) -> MemoryStore {
    let store = MemoryStore::for_dirs(dir, dir);
    store
        .write(Scope::Global, NewEntry::new(Kind::Fact, "Build", text))
        .unwrap();
    store
}

fn read(dir: &Path) -> String {
    let store = MemoryStore::for_dirs(dir, dir);
    store.list(&[Scope::Global], None, 10).unwrap()[0]
        .text
        .clone()
}

#[test]
fn moves_a_closed_database_once_and_preserves_a_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join(".config/pled");
    let new = tmp.path().join("AppData/Roaming/Pled");
    drop(note(&old, "original"));
    migrate(&old, &new).unwrap();
    assert_eq!(read(&new), "original");
    assert!(!old.join("memory.db").exists());
    assert_eq!(read(&old.join("memory.db.migrated")), "original");
    drop(note(&new, "current"));
    migrate(&old, &new).unwrap();
    assert_eq!(read(&new), "current");
}

#[test]
fn takes_committed_wal_rows_and_leaves_an_open_database_intact() {
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join("old");
    let new = tmp.path().join("new");
    let open = note(&old, "in the WAL");
    assert!(old.join("memory.db-wal").exists());
    migrate(&old, &new).unwrap();
    assert_eq!(read(&new), "in the WAL");
    assert_eq!(read(&old), "in the WAL");
    drop(open);
}

#[test]
fn conflicting_databases_and_existing_backups_are_never_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join("old");
    let new = tmp.path().join("new");
    drop(note(&old, "old"));
    drop(note(&new, "new"));
    migrate(&old, &new).unwrap();
    assert_eq!(read(&old), "old");
    assert_eq!(read(&new), "new");
    let backup = old.join("memory.db.migrated");
    drop(note(&backup, "saved"));
    let other = tmp.path().join("other");
    migrate(&old, &other).unwrap();
    assert_eq!(read(&backup), "saved");
    assert_eq!(read(&other), "old");
    assert_eq!(read(&old), "old");
}

#[test]
fn orphaned_destination_journal_is_not_attached_to_the_legacy_db() {
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join("old");
    drop(note(&old, "original"));
    let wal = tmp.path().join("memory.db-wal");
    std::fs::write(&wal, b"preserve").unwrap();
    assert!(migrate(&old, tmp.path()).is_err());
    assert_eq!(std::fs::read(wal).unwrap(), b"preserve");
    assert!(!tmp.path().join("memory.db").exists());
    assert_eq!(read(&old), "original");
}

#[test]
fn broken_source_never_publishes_a_partial_database() {
    let tmp = tempfile::tempdir().unwrap();
    let new = tmp.path().join("new");
    let old = tmp.path().join("memory.db");
    std::fs::write(&old, b"not SQLite").unwrap();
    assert!(migrate(tmp.path(), &new).is_err());
    assert!(!new.join("memory.db").exists());
    assert_eq!(std::fs::read(&old).unwrap(), b"not SQLite");
}
