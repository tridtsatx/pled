use super::*;
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows_sys::Win32::Security::{
    AccessCheck, DuplicateToken, EqualSid, GENERIC_MAPPING, GetAce, IsTokenRestricted, IsValidSid,
    IsWellKnownSid, PRIVILEGE_SET, SecurityImpersonation, TOKEN_DEFAULT_DACL, TokenRestrictedSids,
    WinLogonIdsSid,
};

#[test]
fn launch_token_is_restricted() {
    let token = Token::new().expect("create launch token");
    assert_ne!(
        unsafe { IsTokenRestricted(token.handle.as_raw_handle()) },
        0
    );
}

#[test]
fn launch_capabilities_are_valid_unique_and_in_the_restricted_token() {
    let first = Token::new().expect("first launch token");
    let second = Token::new().expect("second launch token");
    assert_ne!(first.capability, second.capability);
    assert_ne!(first.desktop, second.desktop);
    assert_eq!(first.desktop.last(), Some(&0));
    for token in [&first, &second] {
        let sid = token.capability.as_ptr().cast_mut().cast();
        assert_ne!(unsafe { IsValidSid(sid) }, 0);
        assert_eq!(
            unsafe { GetLengthSid(sid) } as usize,
            size_of_val(token.capability.as_slice())
        );
        let info = token_information(token.handle.as_raw_handle(), TokenRestrictedSids)
            .expect("restricted SIDs");
        let groups = unsafe { &*info.as_ptr().cast::<TOKEN_GROUPS>() };
        let entries = unsafe {
            std::slice::from_raw_parts(groups.Groups.as_ptr(), groups.GroupCount as usize)
        };
        assert!(
            entries
                .iter()
                .any(|entry| unsafe { EqualSid(entry.Sid, sid) } != 0)
        );
        assert_eq!(
            entries.len(),
            4,
            "capability, Users, Everyone and logon only"
        );
        for kind in [WinBuiltinUsersSid, WinWorldSid, WinLogonIdsSid] {
            assert!(
                entries
                    .iter()
                    .any(|entry| unsafe { IsWellKnownSid(entry.Sid, kind) } != 0)
            );
        }
    }
}

#[test]
fn private_desktop_is_open_until_the_launch_token_drops() {
    use windows_sys::Win32::System::StationsAndDesktops::{DESKTOP_READOBJECTS, OpenDesktopW};

    let token = Token::new().expect("launch token");
    let name = token.desktop.clone();
    let desktop = unsafe { OpenDesktopW(name.as_ptr(), 0, 0, DESKTOP_READOBJECTS) };
    assert!(!desktop.is_null(), "private startup desktop is open");
    assert_ne!(unsafe { CloseDesktop(desktop) }, 0);
    drop(token);
    let desktop = unsafe { OpenDesktopW(name.as_ptr(), 0, 0, DESKTOP_READOBJECTS) };
    if !desktop.is_null() {
        unsafe { CloseDesktop(desktop) };
        panic!("private desktop survived the launch token");
    }
}

#[test]
fn default_ipc_dacl_is_private_to_the_owner_and_launch() {
    let token = Token::new().expect("launch token");
    let user = token_information(token.handle.as_raw_handle(), TokenUser).unwrap();
    let owner = unsafe { &*user.as_ptr().cast::<TOKEN_USER>() }.User.Sid;
    let capability = token.capability.as_ptr().cast_mut().cast();
    let info =
        token_information(token.handle.as_raw_handle(), TokenDefaultDacl).expect("default DACL");
    let dacl = unsafe { &*info.as_ptr().cast::<TOKEN_DEFAULT_DACL>() }.DefaultDacl;
    assert!(!dacl.is_null());
    assert_eq!(unsafe { (*dacl).AceCount }, 2);
    let mut has_owner = false;
    let mut has_capability = false;
    for index in 0..unsafe { (*dacl).AceCount } {
        let mut ace = ptr::null_mut();
        assert_ne!(unsafe { GetAce(dacl, u32::from(index), &mut ace) }, 0);
        let sid = unsafe {
            ptr::addr_of!(
                (*ace.cast::<windows_sys::Win32::Security::ACCESS_ALLOWED_ACE>()).SidStart
            )
            .cast_mut()
            .cast()
        };
        has_owner |= unsafe { EqualSid(sid, owner) } != 0;
        has_capability |= unsafe { EqualSid(sid, capability) } != 0;
    }
    assert!(has_owner && has_capability);
}

#[test]
fn owner_only_read_is_denied_by_restricted_sid_check() {
    let token = Token::new().expect("launch token");
    let user = token_information(token.handle.as_raw_handle(), TokenUser).expect("token user");
    let sid = unsafe { &*user.as_ptr().cast::<TOKEN_USER>() }.User.Sid;
    let mut text = ptr::null_mut();
    assert_ne!(unsafe { ConvertSidToStringSidW(sid, &mut text) }, 0);
    let text_owner = LocalAllocation(text.cast());
    let mut len = 0;
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    let user_sid =
        String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) }).expect("SID text");
    drop(text_owner);
    let sddl: Vec<u16> = format!("O:{user_sid}G:{user_sid}D:(A;;GR;;;{user_sid})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut descriptor = ptr::null_mut();
    assert_ne!(
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                ptr::null_mut(),
            )
        },
        0
    );
    let _descriptor = LocalAllocation(descriptor);
    let mut raw = ptr::null_mut();
    assert_ne!(
        unsafe {
            DuplicateToken(
                token.handle.as_raw_handle(),
                SecurityImpersonation,
                &mut raw,
            )
        },
        0
    );
    let impersonation = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mapping = GENERIC_MAPPING {
        GenericRead: 1,
        GenericWrite: 2,
        GenericExecute: 4,
        GenericAll: 7,
    };
    let mut privileges = unsafe { std::mem::zeroed::<PRIVILEGE_SET>() };
    let mut privileges_len = size_of::<PRIVILEGE_SET>() as u32;
    let mut granted = 0;
    let mut allowed = 0;
    assert_ne!(
        unsafe {
            AccessCheck(
                descriptor,
                impersonation.as_raw_handle(),
                1,
                &mapping,
                &mut privileges,
                &mut privileges_len,
                &mut granted,
                &mut allowed,
            )
        },
        0
    );
    assert_eq!(
        allowed, 0,
        "owner identity must not bypass restricted read checks"
    );
}
