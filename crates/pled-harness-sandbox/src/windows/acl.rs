//! Per-launch ACL lease. Adapted from OpenAI Codex windows-sandbox-rs
//! (Apache-2.0), acl.rs, deny_read_acl.rs and spawn_prep.rs. Unlike Codex
//! we never materialize missing paths or keep persistent capability grants.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, SE_FILE_OBJECT,
    SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, AccessCheck, DACL_SECURITY_INFORMATION, DeleteAce,
    DuplicateToken, EqualSid, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetAce, INHERITED_ACE,
    OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, PSECURITY_DESCRIPTOR,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, SecurityImpersonation,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ALL_ACCESS, FILE_APPEND_DATA,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
    GetFileInformationByHandle, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW,
    READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::SystemServices::{
    ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, FILE_PERSISTENT_ACLS,
};

use super::token::Token;
use crate::{SandboxPolicy, check::covering_root, is_within};

// Never FILE_DELETE_CHILD: it would let the parent override a child's deny.
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
const MODIFY: u32 = READ | FILE_GENERIC_WRITE | DELETE;
// FILE_GENERIC_WRITE includes SYNCHRONIZE and READ_CONTROL, needed for reads.
const DENY_WRITE: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | FILE_DELETE_CHILD
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER;

// Serialize the read/modify/write of a DACL, not the commands using it.
static EDIT: Mutex<()> = Mutex::new(());

pub(super) struct Grants {
    sid: Vec<u32>,
    files: Vec<File>,
}

impl Grants {
    pub(super) fn apply(policy: &SandboxPolicy, token: &Token) -> io::Result<Self> {
        let mut grants = Self {
            sid: token.capability.clone(),
            files: Vec::new(),
        };
        let fold = policy.case_insensitive_paths;
        for (roots, mask) in [
            (&policy.read_only_roots, READ),
            (&policy.writable_roots, MODIFY),
        ] {
            for path in roots {
                if covering_root(&policy.denied_read, path, fold).is_some() {
                    continue;
                }
                let rights = if covering_root(&policy.denied_write, path, fold).is_some() {
                    READ
                } else {
                    mask
                };
                // System installations often grant Users read/execute but
                // rightly refuse WRITE_DAC. Don't edit ACLs unnecessarily.
                if rights == READ {
                    let Some(file) = open(path, false)? else {
                        continue;
                    };
                    if Dacl::read(&file)?.readable_by(token)? {
                        continue;
                    }
                }
                grants.add(path, rights, false, true)?;
            }
        }
        let mut ancestors = BTreeSet::new();
        for (paths, mask) in [
            (&policy.denied_read, FILE_ALL_ACCESS),
            (&policy.denied_write, DENY_WRITE),
        ] {
            for path in paths {
                grants.add(path, mask, true, true)?;
                // A rename of an enclosing directory moves the protected file too.
                for parent in path.ancestors().skip(1) {
                    if !policy
                        .writable_roots
                        .iter()
                        .any(|root| is_within(parent, root, fold))
                    {
                        break;
                    }
                    ancestors.insert(parent);
                }
            }
        }
        for path in ancestors {
            grants.add(path, DELETE | FILE_DELETE_CHILD, true, false)?;
        }
        Ok(grants)
    }

    fn add(&mut self, path: &Path, mask: u32, deny: bool, inherit: bool) -> io::Result<()> {
        let Some(file) = open(path, true)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?
        else {
            return Ok(());
        };
        let _lock = EDIT.lock().unwrap_or_else(|e| e.into_inner());
        let dacl = Dacl::read(&file)?;
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: mask,
            grfAccessMode: if deny { DENY_ACCESS } else { GRANT_ACCESS },
            grfInheritance: if inherit {
                SUB_CONTAINERS_AND_OBJECTS_INHERIT
            } else {
                0
            },
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                ptstrName: self.sid.as_mut_ptr().cast(),
                ..Default::default()
            },
        };
        let mut new = null_mut();
        // SAFETY: the SID and source descriptor outlive the call. The API
        // returns an independently allocated ACL, freed after SetSecurityInfo.
        unsafe {
            check(SetEntriesInAclW(1, &entry, dacl.acl, &mut new))?;
            let result = set(&file, new);
            LocalFree(new.cast());
            result?;
        }
        self.files.push(file);
        Ok(())
    }
}

impl Drop for Grants {
    fn drop(&mut self) {
        // Re-read, don't restore snapshots: another task may have acquired
        // its own grant in the meantime. Handles pin exactly the original objects.
        for file in self.files.iter().rev() {
            let _lock = EDIT.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(err) = Dacl::read(file).and_then(|dacl| dacl.remove(file, &self.sid)) {
                log::warn!("sandbox: removing temporary capability ACE: {err}");
            }
        }
    }
}

fn open(path: &Path, edit: bool) -> io::Result<Option<File>> {
    let file = match OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES | if edit { WRITE_DAC } else { 0 })
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let handle = file.as_raw_handle();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut flags = 0;
    // SAFETY: borrowed live file handle and writable out parameters. Only the
    // flags are requested from the volume; all other buffers are optional.
    unsafe {
        if GetFileInformationByHandle(handle, &mut info) == 0
            || GetVolumeInformationByHandleW(
                handle,
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut flags,
                null_mut(),
                0,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if flags & FILE_PERSISTENT_ACLS == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.nNumberOfLinks > 1
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unsafe or unsupported ACL target",
        ));
    }
    // A junction in an intermediate component could have changed since resolution.
    let mut name = vec![0u16; path.as_os_str().len() + 16];
    // SAFETY: `name` has room for the declared number of UTF-16 code units.
    let len = unsafe { GetFinalPathNameByHandleW(handle, name.as_mut_ptr(), name.len() as u32, 0) }
        as usize;
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    if len >= name.len() || std::ffi::OsString::from_wide(&name[..len]) != path {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ACL target changed after resolution",
        ));
    }
    Ok(Some(file))
}

fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

struct Dacl {
    descriptor: PSECURITY_DESCRIPTOR,
    acl: *mut ACL,
}

impl Dacl {
    fn read(file: &File) -> io::Result<Self> {
        let mut descriptor = null_mut();
        let mut acl = null_mut();
        // SAFETY: GetSecurityInfo returns the DACL inside its owned descriptor.
        unsafe {
            check(GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut acl,
                null_mut(),
                &mut descriptor,
            ))?;
        }
        let result = Self { descriptor, acl };
        if acl.is_null() {
            // Replacing an unrestricted NULL DACL with a SID-only ACL locks out the user.
            return Err(io::Error::new(io::ErrorKind::Unsupported, "NULL DACL"));
        }
        Ok(result)
    }

    fn readable_by(&self, token: &Token) -> io::Result<bool> {
        let mapping = GENERIC_MAPPING {
            GenericRead: FILE_GENERIC_READ,
            GenericWrite: FILE_GENERIC_WRITE,
            GenericExecute: FILE_GENERIC_EXECUTE,
            GenericAll: FILE_ALL_ACCESS,
        };
        let mut raw = null_mut();
        let mut allowed = 0;
        let mut granted = 0;
        let mut bytes = size_of::<PRIVILEGE_SET>() as u32;
        // SAFETY: AccessCheck needs an impersonation token and a descriptor
        // including owner and group. No thread actually impersonates the child.
        unsafe {
            if DuplicateToken(
                token.handle.as_raw_handle(),
                SecurityImpersonation,
                &mut raw,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let client = OwnedHandle::from_raw_handle(raw);
            let mut privileges = std::mem::zeroed::<PRIVILEGE_SET>();
            if AccessCheck(
                self.descriptor,
                client.as_raw_handle(),
                READ,
                &mapping,
                &mut privileges,
                &mut bytes,
                &mut granted,
                &mut allowed,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(allowed != 0)
    }

    fn len(&self) -> u32 {
        // SAFETY: `acl` belongs to the descriptor held by self.
        unsafe { u32::from((*self.acl).AceCount) }
    }

    fn belongs_to(&self, index: u32, sid: &[u32]) -> io::Result<bool> {
        let mut ace = null_mut();
        // SAFETY: the system validates the index. Standard allow and deny
        // ACEs have the same header, mask and inline SID layout.
        unsafe {
            if GetAce(self.acl, index, &mut ace) == 0 {
                return Err(io::Error::last_os_error());
            }
            let header = &*ace.cast::<ACE_HEADER>();
            if u32::from(header.AceFlags) & INHERITED_ACE != 0
                || !matches!(
                    u32::from(header.AceType),
                    ACCESS_ALLOWED_ACE_TYPE | ACCESS_DENIED_ACE_TYPE
                )
            {
                return Ok(false);
            }
            let trustee = &raw mut (*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart;
            Ok(EqualSid(trustee.cast(), sid.as_ptr().cast_mut().cast()) != 0)
        }
    }

    fn remove(self, file: &File, sid: &[u32]) -> io::Result<()> {
        let mut changed = false;
        for i in (0..self.len()).rev() {
            if self.belongs_to(i, sid)? {
                // SAFETY: private descriptor copy, traversed in reverse index order.
                if unsafe { DeleteAce(self.acl, i) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                changed = true;
            }
        }
        if changed {
            // SAFETY: descriptor still owns the edited ACL.
            unsafe {
                set(file, self.acl)?;
            }
        }
        Ok(())
    }
}

impl Drop for Dacl {
    fn drop(&mut self) {
        // SAFETY: returned by GetSecurityInfo, owned exclusively by self.
        unsafe {
            LocalFree(self.descriptor);
        }
    }
}

unsafe fn set(file: &File, acl: *const ACL) -> io::Result<()> {
    // SAFETY: caller keeps `acl` valid, the handle was opened with WRITE_DAC.
    unsafe {
        check(SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        ))
    }
}

#[cfg(test)]
#[path = "acl_tests.rs"]
mod acl_tests;
