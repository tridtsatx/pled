use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt;
use windows_sys::Win32::Security::{
    IsWellKnownSid, SE_DACL_PROTECTED, WinBuiltinAdministratorsSid,
};

#[test]
fn pipe_security_never_relies_on_the_tokens_default_owner() {
    // Check before creation: a non-elevated token can hide a missing owner on the live pipe.
    let descriptor = super::private_descriptor(None).expect("pipe descriptor");
    let (owner, defaulted) = descriptor.owner().expect("pipe owner");
    assert!(
        !owner.is_null() && !defaulted,
        "an explicit owner is required"
    );
    // SAFETY: the descriptor owns this non-null SID for the duration of the check.
    assert_eq!(
        unsafe { IsWellKnownSid(owner.cast_mut(), WinBuiltinAdministratorsSid) },
        0,
        "Administrators must not own the pipe"
    );
    let (control, _) = descriptor.control_and_revision().expect("descriptor flags");
    assert_ne!(control & SE_DACL_PROTECTED, 0, "block inherited grants");
}
