//! Paired-host storage helpers and `KeyVault` -> `IdentityCipher` adaptation.

use std::path::Path;
use std::sync::Arc;

use pled_harness_config::Paths;
use pled_harness_remote::device::DeviceIdentity;
use pled_harness_remote::keys::room_id_hex;
use pled_harness_remote_client::hosts::{RemoteHost, is_valid_name, new_host, paired_names};
use pled_harness_remote_client::{IdentityCipher, identity_path};

use crate::types::{KeyVault, RcError, RcHostInfo};

const MACHINE_NAME_FILE: &str = "machine-name";

/// Adapts a UniFFI [`KeyVault`] callback interface to `pled_harness_remote::IdentityCipher`.
pub struct VaultAdapter(pub Arc<dyn KeyVault>);

impl IdentityCipher for VaultAdapter {
    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.0.seal(bytes.to_vec()).map_err(|err| err.to_string())
    }

    fn open(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.0.unseal(bytes.to_vec()).map_err(|err| err.to_string())
    }
}

pub fn sanitize_machine_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

pub fn load_machine_name(host_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(host_dir.join(MACHINE_NAME_FILE)).ok()?;
    sanitize_machine_name(&raw)
}

pub fn save_machine_name(host_dir: &Path, name: &str) {
    let Some(clean) = sanitize_machine_name(name) else {
        return;
    };
    let tmp = host_dir.join("machine-name.tmp");
    let dest = host_dir.join(MACHINE_NAME_FILE);
    if std::fs::write(&tmp, format!("{clean}\n")).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
    }
}

pub fn host_info(
    name: &str,
    identity: &DeviceIdentity,
    machine_name: Option<String>,
) -> RcHostInfo {
    RcHostInfo {
        name: name.to_owned(),
        relay_url: identity.relay_url.clone(),
        room_id: room_id_hex(&identity.host_key),
        device_name: identity.name.clone(),
        machine_name,
    }
}

pub fn resolve_pair_target(local: &Paths, label: Option<&str>) -> Result<RemoteHost, RcError> {
    let target = match label.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => RemoteHost::new(local, name),
        None => new_host(local),
    };
    target.map_err(|err| RcError::InvalidArgument {
        reason: err.to_string(),
    })
}

pub fn resolve_existing_host(local: &Paths, host_name: &str) -> Result<RemoteHost, RcError> {
    let host_name = host_name.trim();
    if !is_valid_name(host_name) {
        return Err(RcError::InvalidArgument {
            reason: format!("invalid host name: {host_name}"),
        });
    }
    let host = RemoteHost::new(local, host_name).map_err(|err| RcError::InvalidArgument {
        reason: err.to_string(),
    })?;
    if !identity_path(host.dir()).is_file() {
        return Err(RcError::NotPaired {
            host: host_name.to_owned(),
        });
    }
    Ok(host)
}

pub fn list_hosts(local: &Paths, vault: &VaultAdapter) -> Result<Vec<RcHostInfo>, RcError> {
    let names = paired_names(local).map_err(|err| RcError::Io {
        reason: err.to_string(),
    })?;
    let mut hosts = Vec::with_capacity(names.len());
    for name in names {
        let host = RemoteHost::new(local, &name).map_err(|err| RcError::InvalidArgument {
            reason: err.to_string(),
        })?;
        let path = identity_path(host.dir());
        let Some(identity) =
            DeviceIdentity::load_protected(&path, vault).map_err(|err| RcError::Vault {
                reason: err.to_string(),
            })?
        else {
            continue;
        };
        let machine_name = load_machine_name(host.dir());
        hosts.push(host_info(&name, &identity, machine_name));
    }
    Ok(hosts)
}

pub fn remove_host_dir(local: &Paths, host_name: &str) -> Result<(), RcError> {
    let host = resolve_existing_host(local, host_name)?;
    std::fs::remove_dir_all(host.dir()).map_err(|err| RcError::Io {
        reason: err.to_string(),
    })
}
