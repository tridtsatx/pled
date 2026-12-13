use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, HandleOrNull, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::{addr_of_mut, null_mut};

use pled_harness_client::daemon_status;
use pled_harness_config::{APP_VERSION, Paths};
use pled_harness_ipc::Endpoint;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    GetKernelObjectSecurity, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
    GetTokenInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER,
    TokenUser, WinCreatorOwnerRightsSid, WinLocalSystemSid,
};
use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

// The harness does not otherwise need windows-sys's System_Pipes feature.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetNamedPipeServerProcessId(pipe: HANDLE, pid: *mut u32) -> i32;
}

struct StopDaemon<'a> {
    root: &'a Path,
    process: Option<OwnedHandle>,
}

impl Drop for StopDaemon<'_> {
    fn drop(&mut self) {
        let stop = super::pled(self.root)
            .args(["daemon", "stop", "--force"])
            .output();
        let mut exited = false;
        if let Some(process) = &self.process {
            let handle = process.as_raw_handle();
            // SAFETY: this is the pinned server of our private pipe, never a reopened PID.
            unsafe {
                exited = WaitForSingleObject(handle, 5_000) == WAIT_OBJECT_0;
                if !exited {
                    TerminateProcess(handle, 1);
                    WaitForSingleObject(handle, 5_000);
                }
            }
        }
        if !std::thread::panicking() {
            let stop = stop.expect("run daemon stop");
            assert!(
                stop.status.success() && exited,
                "daemon did not stop cleanly: {stop:?}"
            );
        }
    }
}

#[tokio::test]
async fn autostarted_daemon_keeps_a_private_pipe_after_console_close() {
    const CHILD: &str = "W01_PIPE_CONSOLE_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        let output = super::pled(root)
            .args(["sessions", "list"])
            .output()
            .unwrap();
        assert!(output.status.success(), "sessions list: {output:?}");
        let socket = Paths::under(&root.join("home")).socket_path();
        let before = daemon_status(&socket, APP_VERSION)
            .await
            .expect("daemon before close");
        fs::write(root.join("before.pid"), before.pid.to_string()).unwrap();

        // FreeConsole destroys the console only when its last client leaves. An
        // attached daemon would keep it alive and make a plain exit a false pass.
        let mut clients = [0u32; 2];
        // SAFETY: a writable buffer of the advertised size in the private console child.
        let count = unsafe { GetConsoleProcessList(clients.as_mut_ptr(), clients.len() as u32) };
        assert_eq!(count, 1, "unexpected console clients: {clients:?}");
        assert_eq!(clients[0], std::process::id());
        // SAFETY: detaches this process alone, never the outer test runner.
        assert_ne!(
            unsafe { FreeConsole() },
            0,
            "{}",
            io::Error::last_os_error()
        );
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut daemon = StopDaemon {
        root,
        process: None,
    };
    let output = Command::new(std::env::current_exe().unwrap())
        .creation_flags(CREATE_NEW_CONSOLE)
        .args([
            "--exact",
            "pipe::autostarted_daemon_keeps_a_private_pipe_after_console_close",
            "--nocapture",
        ])
        .env(CHILD, root)
        .output()
        .unwrap();
    assert!(output.status.success(), "console child: {output:?}");
    let pid: u32 = fs::read_to_string(root.join("before.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let socket = Paths::under(&root.join("home")).socket_path();
    let after = daemon_status(&socket, APP_VERSION)
        .await
        .expect("daemon after close");
    assert_eq!(after.pid, pid, "the original daemon must still answer Ping");

    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(Endpoint::new(socket).to_string())
        .expect("open the daemon pipe as its user");
    // SAFETY: OpenProcess returns a new handle or null. Pin it before verifying
    // the kernel's server PID so cleanup cannot hit a recycled PID.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
    // SAFETY: the returned handle has no other owner.
    let process = OwnedHandle::try_from(unsafe { HandleOrNull::from_raw_handle(raw) }).unwrap();
    let mut server = 0;
    // SAFETY: an open pipe client and a writable PID.
    assert_ne!(
        unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server) },
        0
    );
    assert_eq!(server, pid);
    daemon.process = Some(process);
    assert_private_dacl(&pipe);
}

fn assert_private_dacl(pipe: &File) {
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut bytes = 0;
    let mut token = null_mut();
    // Aligned storage for TOKEN_USER and its variable-length SID (at most 68 bytes).
    let mut user = [0u64; 16];
    // SAFETY: all output buffers are sized in bytes, aligned and kept alive
    // while reading the token SID and the descriptor's owner, ACL and ACEs.
    unsafe {
        assert_ne!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token),
            0
        );
        let ok = GetTokenInformation(
            token,
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut bytes,
        );
        CloseHandle(token);
        assert_ne!(ok, 0, "query the test user's SID");
        let caller = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;

        let handle = pipe.as_raw_handle();
        let mut needed = 0;
        GetKernelObjectSecurity(handle, info, null_mut(), 0, &mut needed);
        assert_ne!(
            needed,
            0,
            "pipe descriptor size: {}",
            io::Error::last_os_error()
        );
        let mut buffer = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
        let sd = buffer.as_mut_ptr().cast();
        assert_ne!(
            GetKernelObjectSecurity(handle, info, sd, needed, &mut bytes),
            0,
            "pipe descriptor: {}",
            io::Error::last_os_error()
        );
        let mut owner = null_mut();
        let mut defaulted = 0;
        assert_ne!(
            GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted),
            0
        );
        assert!(
            !owner.is_null() && EqualSid(owner, caller) != 0,
            "the pipe must belong to this user"
        );

        let mut present = 0;
        let mut acl = null_mut();
        assert_ne!(
            GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted),
            0
        );
        assert!(
            present != 0 && !acl.is_null(),
            "a missing or NULL DACL grants everyone access"
        );
        assert_ne!((*acl).AceCount, 0);
        for index in 0..u32::from((*acl).AceCount) {
            let mut ace = null_mut();
            assert_ne!(GetAce(acl, index, &mut ace), 0);
            assert_eq!(
                (*ace.cast::<ACE_HEADER>()).AceType,
                ACCESS_ALLOWED_ACE_TYPE,
                "unexpected ACE {index}"
            );
            // The SID starts inline at SidStart and can extend beyond the fixed ACE header.
            let sid = addr_of_mut!((*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast();
            assert!(
                EqualSid(sid, caller) != 0
                    || IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0
                    || IsWellKnownSid(sid, WinLocalSystemSid) != 0,
                "ACE {index} grants access outside the owner and SYSTEM"
            );
        }
    }
}
