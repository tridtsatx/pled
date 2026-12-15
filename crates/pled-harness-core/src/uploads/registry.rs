//! The uploads in flight: who started them, how much each holds, when each last moved.
//!
//! * Owner: the [`UploadStore`](super::UploadStore) (one per daemon, held by `Core`); entries
//!   are added by the first piece of an upload and removed when it finishes, fails, expires,
//!   or its [`UploadScope`] (one per connection) is dropped.
//! * Cap: [`MAX_UPLOADS_IN_FLIGHT`] in all, [`MAX_UPLOADS_PER_OWNER`] per paired device (or
//!   local connection) — one device cannot hold every slot — and an upload idle for
//!   [`PARTIAL_TTL`] is dropped when the next one starts (monotonic clock: no file time to
//!   forge, and no timer).
//! * Per upload: its own lock around the file, the running hash and the offset, so pieces of
//!   different uploads never wait for one another and the hash is finished with the last
//!   piece instead of read back in one long pass.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pled_harness_types::{MAX_UPLOADS_IN_FLIGHT, MAX_UPLOADS_PER_OWNER};
use sha2::Sha256;

use super::{UploadError, UploadStore};

/// How long a half-sent upload is kept without a piece arriving.
pub(super) const PARTIAL_TTL: Duration = Duration::from_secs(10 * 60);

/// What one upload in flight holds.
#[derive(Debug)]
pub(super) struct Partial {
    /// The file the pieces are appended to; `None` until it is created and after the last
    /// piece (the file must be closed before it is moved on Windows).
    pub(super) file: Option<fs::File>,
    pub(super) hasher: Sha256,
    pub(super) received: u64,
}

/// The registry's view of an upload: enough to count, expire and drop it without taking its
/// own lock (which a writer may hold while it works on the disk).
#[derive(Debug)]
struct Slot {
    scope: u64,
    owner: Arc<str>,
    sha256: String,
    size: u64,
    touched: Instant,
    path: PathBuf,
    state: Arc<Mutex<Partial>>,
}

#[derive(Debug, Default)]
pub(super) struct Registry {
    slots: HashMap<String, Slot>,
    next_scope: u64,
}

/// A started upload: its id, where it is written and its own state.
pub(super) struct Started {
    pub(super) id: String,
    pub(super) path: PathBuf,
    pub(super) state: Arc<Mutex<Partial>>,
}

impl Registry {
    /// Ids idle for more than `ttl`.
    fn expired(&self, now: Instant, ttl: Duration) -> Vec<String> {
        self.slots
            .iter()
            .filter(|(_, slot)| now.duration_since(slot.touched) > ttl)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Removes the slots in `ids`; the files they were writing.
    fn take(&mut self, ids: &[String]) -> Vec<PathBuf> {
        ids.iter()
            .filter_map(|id| self.slots.remove(id))
            .map(|slot| slot.path)
            .collect()
    }
}

/// One connection's claim on the store. Uploads it starts are counted against its owner
/// (a paired device) and dropped, with their files, when the last holder lets go of the
/// scope — the connection ending is the owner of that cleanup.
#[derive(Debug)]
pub struct UploadScope {
    pub(super) id: u64,
    pub(super) owner: Arc<str>,
    pub(super) store: UploadStore,
}

impl Drop for UploadScope {
    fn drop(&mut self) {
        self.store.drop_scope(self.id);
    }
}

impl UploadStore {
    /// A scope for one connection of `owner` (a device id, or a local client): the quota
    /// counts every scope of the same owner together.
    pub fn scope(&self, owner: impl Into<Arc<str>>) -> UploadScope {
        let mut registry = self.lock_registry();
        registry.next_scope += 1;
        UploadScope {
            id: registry.next_scope,
            owner: owner.into(),
            store: self.clone(),
        }
    }

    fn lock_registry(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.shared
            .registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Registers a new upload for `scope` after dropping the expired ones; refused over the
    /// daemon-wide or the owner's limit. The file is created by the caller, outside the lock.
    pub(super) fn register(
        &self,
        scope: &UploadScope,
        sha256: &str,
        size: u64,
    ) -> Result<Started, UploadError> {
        let id = new_id();
        let path = self.partial_dir().join(format!("{id}.part"));
        let state = Arc::new(Mutex::new(Partial {
            file: None,
            hasher: <Sha256 as sha2::Digest>::new(),
            received: 0,
        }));
        let now = Instant::now();
        let dropped = {
            let mut registry = self.lock_registry();
            let expired = registry.expired(now, self.partial_ttl);
            let dropped = registry.take(&expired);
            if registry.slots.len() >= MAX_UPLOADS_IN_FLIGHT {
                drop(registry);
                remove_files(dropped);
                return Err(UploadError::TooManyInFlight);
            }
            let owned = registry
                .slots
                .values()
                .filter(|slot| slot.owner == scope.owner)
                .count();
            if owned >= MAX_UPLOADS_PER_OWNER {
                drop(registry);
                remove_files(dropped);
                return Err(UploadError::OwnerQuota {
                    limit: MAX_UPLOADS_PER_OWNER,
                });
            }
            registry.slots.insert(
                id.clone(),
                Slot {
                    scope: scope.id,
                    owner: scope.owner.clone(),
                    sha256: sha256.to_owned(),
                    size,
                    touched: now,
                    path: path.clone(),
                    state: state.clone(),
                },
            );
            dropped
        };
        remove_files(dropped);
        Ok(Started { id, path, state })
    }

    /// The upload `id` of `scope` for another piece of `sha256`/`size`, marked as moving
    /// now; unknown (or another connection's, another file's, or expired) is refused.
    pub(super) fn lookup(
        &self,
        scope: &UploadScope,
        id: &str,
        sha256: &str,
        size: u64,
    ) -> Result<Arc<Mutex<Partial>>, UploadError> {
        let now = Instant::now();
        let mut registry = self.lock_registry();
        let Some(slot) = registry.slots.get_mut(id) else {
            return Err(UploadError::UnknownUpload);
        };
        if slot.scope != scope.id || slot.sha256 != sha256 || slot.size != size {
            return Err(UploadError::UnknownUpload);
        }
        if now.duration_since(slot.touched) > self.partial_ttl {
            let paths = registry.take(&[id.to_owned()]);
            drop(registry);
            remove_files(paths);
            return Err(UploadError::UnknownUpload);
        }
        slot.touched = now;
        Ok(slot.state.clone())
    }

    /// Forgets upload `id` and deletes what it wrote.
    pub(super) fn abandon(&self, id: &str) {
        let paths = self.lock_registry().take(&[id.to_owned()]);
        remove_files(paths);
    }

    /// [`Self::abandon`] for an upload that is `scope`'s (another connection's is left alone).
    pub(super) fn abandon_owned(&self, scope: &UploadScope, id: &str) {
        let paths = {
            let mut registry = self.lock_registry();
            if registry
                .slots
                .get(id)
                .is_some_and(|slot| slot.scope == scope.id)
            {
                registry.take(&[id.to_owned()])
            } else {
                Vec::new()
            }
        };
        remove_files(paths);
    }

    /// Forgets upload `id` (it is finished or failed in a way that removes the file itself).
    pub(super) fn forget(&self, id: &str) {
        self.lock_registry().slots.remove(id);
    }

    /// Drops every upload `scope` started: its connection is gone.
    fn drop_scope(&self, scope: u64) {
        let paths = {
            let mut registry = self.lock_registry();
            let ids: Vec<String> = registry
                .slots
                .iter()
                .filter(|(_, slot)| slot.scope == scope)
                .map(|(id, _)| id.clone())
                .collect();
            registry.take(&ids)
        };
        remove_files(paths);
    }

    /// The ids of the uploads in flight, for the eviction sweep.
    pub(super) fn live_ids(&self) -> std::collections::HashSet<String> {
        self.lock_registry().slots.keys().cloned().collect()
    }

    /// Drops the uploads idle past [`PARTIAL_TTL`].
    pub(super) fn drop_expired(&self) {
        let now = Instant::now();
        let paths = {
            let mut registry = self.lock_registry();
            let expired = registry.expired(now, self.partial_ttl);
            registry.take(&expired)
        };
        remove_files(paths);
    }

    /// Uploads in flight (tests and diagnostics).
    pub fn in_flight(&self) -> usize {
        self.lock_registry().slots.len()
    }
}

fn remove_files(paths: Vec<PathBuf>) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

/// 128 random bits as lowercase hex: the host's name for an upload, unguessable for another
/// connection.
fn new_id() -> String {
    format!("{:032x}", rand::random::<u128>())
}
