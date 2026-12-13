//! The devices paired with this installation: name, static public key, when it paired
//! and when it was last seen. Kept in `devices.json` next to the host key; revoking
//! removes the record (the host then refuses its key).

use std::path::{Path, PathBuf};

use pled_harness_types::{REMOTE_DEVICE_NAME_MAX_CHARS, REMOTE_MAX_DEVICES, RemoteDeviceInfo};
use serde::{Deserialize, Serialize};

use crate::error::RemoteError;
use crate::files::{read_optional, write_private};
use crate::keys::{PublicKey, b64, device_id, key_from_b64};

const DEVICES_FILE: &str = "devices.json";
const DEFAULT_NAME: &str = "Device";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRecord {
    pub name: String,
    pub public: PublicKey,
    pub paired_at: i64,
    pub last_seen: Option<i64>,
}

impl DeviceRecord {
    pub fn id(&self) -> String {
        device_id(&self.public)
    }

    pub fn info(&self, connected: bool) -> RemoteDeviceInfo {
        RemoteDeviceInfo {
            id: self.id(),
            name: self.name.clone(),
            public_key: b64(&self.public),
            paired_at: self.paired_at,
            last_seen: self.last_seen,
            connected,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct FileRecord {
    name: String,
    public_key: String,
    paired_at: i64,
    #[serde(default)]
    last_seen: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct FileFormat {
    #[serde(default)]
    devices: Vec<FileRecord>,
}

/// A device name as stored: control characters dropped, trimmed, capped, never empty.
pub fn sanitize_name(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    let capped: String = clean
        .trim()
        .chars()
        .take(REMOTE_DEVICE_NAME_MAX_CHARS)
        .collect();
    let capped = capped.trim().to_string();
    if capped.is_empty() {
        DEFAULT_NAME.to_string()
    } else {
        capped
    }
}

pub struct DeviceStore {
    path: PathBuf,
    devices: Vec<DeviceRecord>,
}

impl DeviceStore {
    /// Loads `dir/devices.json`; a missing file is an empty list, a damaged one an
    /// error (it is not silently replaced: that would unpair every device).
    pub fn load(dir: &Path) -> Result<Self, RemoteError> {
        let path = dir.join(DEVICES_FILE);
        let mut devices = Vec::new();
        if let Some(bytes) = read_optional(&path)? {
            let parsed: FileFormat =
                serde_json::from_slice(&bytes).map_err(|error| RemoteError::Store {
                    path: path.clone(),
                    reason: error.to_string(),
                })?;
            for record in parsed.devices.into_iter().take(REMOTE_MAX_DEVICES) {
                devices.push(DeviceRecord {
                    name: sanitize_name(&record.name),
                    public: key_from_b64(&record.public_key).map_err(|error| {
                        RemoteError::Store {
                            path: path.clone(),
                            reason: error.to_string(),
                        }
                    })?,
                    paired_at: record.paired_at,
                    last_seen: record.last_seen,
                });
            }
        }
        Ok(Self { path, devices })
    }

    pub fn devices(&self) -> &[DeviceRecord] {
        &self.devices
    }

    pub fn public_keys(&self) -> Vec<PublicKey> {
        self.devices.iter().map(|d| d.public).collect()
    }

    pub fn get(&self, id: &str) -> Option<&DeviceRecord> {
        self.devices.iter().find(|d| d.id() == id)
    }

    /// Applies `change` and writes the file; on a write error the list is as it was.
    fn edit<T>(
        &mut self,
        change: impl FnOnce(&mut Vec<DeviceRecord>) -> T,
    ) -> Result<T, RemoteError> {
        let before = self.devices.clone();
        let out = change(&mut self.devices);
        if let Err(error) = self.save() {
            self.devices = before;
            return Err(error);
        }
        Ok(out)
    }

    fn save(&self) -> Result<(), RemoteError> {
        let file = FileFormat {
            devices: self
                .devices
                .iter()
                .map(|d| FileRecord {
                    name: d.name.clone(),
                    public_key: b64(&d.public),
                    paired_at: d.paired_at,
                    last_seen: d.last_seen,
                })
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|error| RemoteError::Store {
            path: self.path.clone(),
            reason: error.to_string(),
        })?;
        write_private(&self.path, &bytes)
    }

    /// Adds a device, or renames the one with this key (re-pairing keeps `paired_at`).
    /// A full list refuses a new key.
    pub fn upsert(
        &mut self,
        name: &str,
        public: &PublicKey,
        now: i64,
    ) -> Result<DeviceRecord, RemoteError> {
        let name = sanitize_name(name);
        let known = self.devices.iter().any(|d| &d.public == public);
        if !known && self.devices.len() >= REMOTE_MAX_DEVICES {
            return Err(RemoteError::PairingRefused(format!(
                "{REMOTE_MAX_DEVICES} devices are paired already; revoke one first"
            )));
        }
        self.edit(
            |devices| match devices.iter_mut().find(|d| &d.public == public) {
                Some(device) => device.name = name.clone(),
                None => devices.push(DeviceRecord {
                    name: name.clone(),
                    public: *public,
                    paired_at: now,
                    last_seen: None,
                }),
            },
        )?;
        self.devices
            .iter()
            .find(|d| &d.public == public)
            .cloned()
            .ok_or_else(|| RemoteError::Invalid("device vanished after saving".into()))
    }

    /// Renames; `false` when no device has this id.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<bool, RemoteError> {
        let name = sanitize_name(name);
        self.edit(|devices| match devices.iter_mut().find(|d| d.id() == id) {
            Some(device) => {
                device.name = name;
                true
            }
            None => false,
        })
    }

    /// Removes the device; its key opens no session afterwards.
    pub fn revoke(&mut self, id: &str) -> Result<Option<DeviceRecord>, RemoteError> {
        self.edit(|devices| {
            devices
                .iter()
                .position(|d| d.id() == id)
                .map(|index| devices.remove(index))
        })
    }

    pub fn touch(&mut self, id: &str, now: i64) -> Result<(), RemoteError> {
        self.edit(|devices| {
            if let Some(device) = devices.iter_mut().find(|d| d.id() == id) {
                device.last_seen = Some(now);
            }
        })
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod devices_tests;
