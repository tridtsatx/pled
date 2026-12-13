// Adapted and modified from OpenAI Codex windows-sandbox-rs/{token,cap,desktop}.rs.
// Copyright 2025 OpenAI. Licensed under the Apache License, Version 2.0:
// https://www.apache.org/licenses/LICENSE-2.0
// Unless required by law or agreed in writing, distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, express or implied.
// Changes: ephemeral CSPRNG capabilities, read restrictions, private per-launch desktops,
// aligned SID storage, RAII handles and a non-public IPC default DACL.

use std::ffi::c_void;
use std::io;
use std::mem::{size_of, size_of_val};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, GENERIC_ALL, HANDLE, LocalFree, RtlNtStatusToDosError,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, SetEntriesInAclW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN,
    TRUSTEE_W,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Security::{
    CopySid, CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, GetLengthSid,
    GetSidSubAuthority, GetTokenInformation, InitializeSecurityDescriptor, InitializeSid,
    LUA_TOKEN, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES,
    SID_IDENTIFIER_AUTHORITY, SetSecurityDescriptorDacl, SetSecurityDescriptorOwner,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DEFAULT_DACL,
    TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER,
    TokenDefaultDacl, TokenGroups, TokenUser, WELL_KNOWN_SID_TYPE, WinBuiltinUsersSid, WinWorldSid,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, GetProcessWindowStation,
    GetUserObjectInformationW, OpenWindowStationW, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const SE_GROUP_LOGON_ID: u32 = 0xc000_0000;
// Desktop object rights and READ_CONTROL, excluding DELETE, WRITE_DAC and WRITE_OWNER.
const DESKTOP_PARTICIPANT_ACCESS: u32 = 0x0002_01ff;

pub(super) struct Token {
    pub(super) handle: OwnedHandle,
    pub(super) capability: Vec<u32>,
    pub(super) desktop: Vec<u16>,
    _desktop: PrivateDesktop,
}

impl Token {
    pub(super) fn new() -> io::Result<Self> {
        let mut raw = ptr::null_mut();
        check(unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
                &mut raw,
            )
        })?;
        let base = unsafe { OwnedHandle::from_raw_handle(raw) };
        let capability = random_capability()?;
        let world = well_known_sid(WinWorldSid)?;
        let users = well_known_sid(WinBuiltinUsersSid)?;
        let groups_info = token_information(base.as_raw_handle(), TokenGroups)?;
        let groups = unsafe { &*groups_info.as_ptr().cast::<TOKEN_GROUPS>() };
        let entries = unsafe {
            std::slice::from_raw_parts(groups.Groups.as_ptr(), groups.GroupCount as usize)
        };
        let logon = entries
            .iter()
            .find(|entry| entry.Attributes & SE_GROUP_LOGON_ID == SE_GROUP_LOGON_ID)
            .ok_or_else(|| io::Error::other("sandbox token has no logon SID"))?;
        let logon_sid = copy_sid(logon.Sid)?;
        let user_info = token_information(base.as_raw_handle(), TokenUser)?;
        let owner = unsafe { &*user_info.as_ptr().cast::<TOKEN_USER>() }
            .User
            .Sid;
        let capability_ptr = capability.as_ptr().cast_mut().cast();
        // User/Authenticated Users would let the restricting check bypass workspace ACLs.
        let restrictions =
            [&capability, &users, &world, &logon_sid].map(|sid| SID_AND_ATTRIBUTES {
                Sid: sid.as_ptr().cast_mut().cast(),
                Attributes: 0,
            });
        let mut raw = ptr::null_mut();
        check(unsafe {
            CreateRestrictedToken(
                base.as_raw_handle(),
                // WRITE_RESTRICTED would bypass all capability-based read denies.
                DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
                0,
                ptr::null(),
                0,
                ptr::null(),
                restrictions.len() as u32,
                restrictions.as_ptr(),
                &mut raw,
            )
        })?;
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        // The logon SID admits us to the window station, but granting it on
        // new processes or IPC objects would admit every job in this logon.
        let default_acl = acl(&[(owner, GENERIC_ALL), (capability_ptr, GENERIC_ALL)])?;
        let default_dacl = TOKEN_DEFAULT_DACL {
            DefaultDacl: default_acl.0.cast(),
        };
        check(unsafe {
            SetTokenInformation(
                handle.as_raw_handle(),
                TokenDefaultDacl,
                ptr::from_ref(&default_dacl).cast(),
                size_of::<TOKEN_DEFAULT_DACL>() as u32,
            )
        })?;
        let (_desktop, desktop) = PrivateDesktop::new(owner, &capability)?;
        Ok(Self {
            handle,
            capability,
            desktop,
            _desktop,
        })
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn random_capability() -> io::Result<Vec<u32>> {
    // S-1-5-21 followed by 128 unpredictable bits; SID bytes are DWORD-aligned.
    let mut sid = vec![0u32; 7];
    let authority = SID_IDENTIFIER_AUTHORITY {
        Value: [0, 0, 0, 0, 0, 5],
    };
    check(unsafe { InitializeSid(sid.as_mut_ptr().cast(), &authority, 5) })?;
    unsafe { *GetSidSubAuthority(sid.as_mut_ptr().cast(), 0) = 21 };
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            sid.as_mut_ptr().add(3).cast(),
            16,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ));
    }
    Ok(sid)
}

fn well_known_sid(kind: WELL_KNOWN_SID_TYPE) -> io::Result<Vec<u32>> {
    let mut sid = vec![0u32; SECURITY_MAX_SID_SIZE as usize / size_of::<u32>()];
    let mut bytes = size_of_val(sid.as_slice()) as u32;
    check(unsafe {
        CreateWellKnownSid(kind, ptr::null_mut(), sid.as_mut_ptr().cast(), &mut bytes)
    })?;
    sid.truncate((bytes as usize).div_ceil(size_of::<u32>()));
    Ok(sid)
}

fn copy_sid(source: *mut c_void) -> io::Result<Vec<u32>> {
    let bytes = unsafe { GetLengthSid(source) };
    let mut sid = vec![0u32; (bytes as usize).div_ceil(size_of::<u32>())];
    check(unsafe { CopySid(bytes, sid.as_mut_ptr().cast(), source) })?;
    Ok(sid)
}

fn token_information(handle: HANDLE, class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<usize>> {
    let mut bytes = 0;
    unsafe { GetTokenInformation(handle, class, ptr::null_mut(), 0, &mut bytes) };
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
        return Err(error);
    }
    // TOKEN_GROUPS and TOKEN_USER contain pointers, not just DWORD-aligned SIDs.
    let mut info = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
    check(unsafe {
        GetTokenInformation(handle, class, info.as_mut_ptr().cast(), bytes, &mut bytes)
    })?;
    Ok(info)
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

fn acl(grants: &[(*mut c_void, u32)]) -> io::Result<LocalAllocation> {
    let entries: Vec<_> = grants
        .iter()
        .map(|&(sid, access)| EXPLICIT_ACCESS_W {
            grfAccessPermissions: access,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: 0,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: ptr::null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        })
        .collect();
    let mut raw = ptr::null_mut();
    let status = unsafe {
        SetEntriesInAclW(
            entries.len() as u32,
            entries.as_ptr(),
            ptr::null(),
            &mut raw,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    Ok(LocalAllocation(raw.cast()))
}

// A desktop is closed with CloseDesktop, not CloseHandle. No thread is switched to it,
// so ownership may move across threads with the launch job (Send + Sync).
struct PrivateDesktop(usize);

impl PrivateDesktop {
    fn new(owner: *mut c_void, capability: &[u32]) -> io::Result<(Self, Vec<u16>)> {
        // Do not grant the shared logon SID: other restricted launches must not get in.
        let dacl = acl(&[
            (owner, GENERIC_ALL),
            (
                capability.as_ptr().cast_mut().cast(),
                DESKTOP_PARTICIPANT_ACCESS,
            ),
        ])?;
        let mut descriptor = unsafe { std::mem::zeroed::<SECURITY_DESCRIPTOR>() };
        let descriptor_ptr = ptr::from_mut(&mut descriptor).cast();
        check(unsafe { InitializeSecurityDescriptor(descriptor_ptr, 1) })?;
        check(unsafe { SetSecurityDescriptorOwner(descriptor_ptr, owner, 0) })?;
        check(unsafe { SetSecurityDescriptorDacl(descriptor_ptr, 1, dacl.0.cast(), 0) })?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor_ptr,
            bInheritHandle: 0,
        };
        let name = format!(
            "PledSandbox-{:08x}{:08x}{:08x}{:08x}",
            capability[3], capability[4], capability[5], capability[6]
        );
        let name_wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            CreateDesktopW(
                name_wide.as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                &attributes,
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok((Self(handle as usize), name_wide))
    }
}

impl Drop for PrivateDesktop {
    fn drop(&mut self) {
        unsafe { CloseDesktop(self.0 as *mut c_void) };
    }
}

pub(super) struct Station(pub(super) HANDLE);

impl Station {
    pub(super) fn open() -> io::Result<Self> {
        // Service stations do not grant the logon SID access. Pass a handle
        // instead of editing the shared station or relaxing the token.
        const WINSTA_READATTRIBUTES: u32 = 0x0002;
        let name = window_station_name()?;
        let handle = unsafe { OpenWindowStationW(name.as_ptr(), 1, WINSTA_READATTRIBUTES) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        unsafe { CloseWindowStation(self.0) };
    }
}

fn window_station_name() -> io::Result<Vec<u16>> {
    let station = unsafe { GetProcessWindowStation() };
    if station.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut bytes = 0;
    unsafe { GetUserObjectInformationW(station, UOI_NAME, ptr::null_mut(), 0, &mut bytes) };
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
        return Err(error);
    }
    let mut name = vec![0u16; (bytes as usize).div_ceil(size_of::<u16>())];
    check(unsafe {
        GetUserObjectInformationW(
            station,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        )
    })?;
    Ok(name)
}

#[cfg(test)]
#[path = "token_tests.rs"]
mod tests;
