"""bwrap sandbox for every pled process of a training run (python3 stdlib only).

Why: the scenarios EXECUTE what the model asked for (shell, edits, writes), against a scratch
copy of scripts/pgo/sample. A real model recorded as a fixture once wandered out of it (`ls /home`,
the owner's repository, ~/.cargo) and replay would redo that on every run. The sandbox makes
the work dir the only writable place and hides the rest of the machine:

  visible, read-only   /usr (+ the /bin /sbin /lib /lib64 links), a minimal /etc (resolver, CA
                       certificates, passwd/group, ld.so cache, fonts), the binary
                       as /opt/pled/pled
  visible, read-write  the scratch dir (work tree, HOME, XDG_*, runtime dir) at its own path, the
                       directory of LLVM_PROFILE_FILE, a private 256 MiB tmpfs /tmp
  special              /proc and a minimal /dev; for the GUI the one Xvfb socket
  hidden               the real HOME, /home, /root, /mnt, /media, /srv, /sys, the repo checkout
                       (bind targets such as the profile dir show up as empty parent dirs)
  namespaces           pid, ipc, uts and (via user) a fresh uid map are unshared and capabilities
                       dropped; --die-with-parent and --new-session (no TIOCSTI into the owner's
                       terminal) apply. All replay processes share one private network namespace:
                       just lo, with the fixture server, not host loopback or the internet.
                       Only an explicit recording uses the host network.

Nested sandboxes: inside another bwrap (an agent harness) the kernel refuses a fresh /proc
("Can't mount proc"). `--shared-proc` then keeps the host /proc and the host pid namespace:
files stay hidden, but every process of the same user is visible and its /proc/<pid>/environ is
readable. Fine for replaying audited fixtures, NOT for recording (the real API key lives in the
mock server's environment and the owner's processes have theirs), so recording refuses it.

ponytail: no seccomp filter and no cgroup limits; add them if a model ever loops on fork/alloc.
"""

import os
import shutil
import socket
import subprocess
import sys

BWRAP = "/usr/bin/bwrap"
SANDBOX_BINARY = "/opt/pled/pled"
SANDBOX_PATH = "/usr/bin:/bin"
TMP_BYTES = 256 << 20
# Top-level /etc entries a command may need; absent ones are skipped (--ro-bind-try).
ETC = ("resolv.conf", "hosts", "nsswitch.conf", "host.conf", "passwd", "group", "localtime",
       "ld.so.cache", "ld.so.conf", "ld.so.conf.d", "ssl", "ca-certificates", "fonts", "os-release", "gitconfig")
# Directories at / that are links into /usr on a merged-/usr system and real directories elsewhere.
USR_LINKS = ("bin", "sbin", "lib", "lib64")


class SandboxError(Exception):
    pass


def find_bwrap():
    path = BWRAP if os.access(BWRAP, os.X_OK) else shutil.which("bwrap")
    if path is None:
        raise SandboxError(
            "bwrap (bubblewrap) is not installed: the training run executes model-chosen commands and "
            "refuses to do that unsandboxed. Install it, or pass --no-sandbox to debug at your own risk."
        )
    return path


def isolate_replay():
    """Put the driver, fixture server and every nested sandbox on the same private lo.

    This outer bwrap changes only networking; the driver needs its normal filesystem
    to export the samples. The per-process sandboxes below still restrict each pled.
    """
    namespace = os.readlink("/proc/self/ns/net")
    parent = os.environ.pop("_PGO_PARENT_NETNS", None)
    if parent is not None:
        if parent == namespace or {name for _, name in socket.if_nameindex()} != {"lo"}:
            raise SandboxError("replay requires a private loopback-only network namespace")
        return
    bwrap = find_bwrap()
    os.execv(bwrap, [bwrap, "--die-with-parent", "--unshare-net", "--dev-bind", "/", "/",
                     "--setenv", "_PGO_PARENT_NETNS", namespace, "--", sys.executable, *sys.argv])


def _bindable(path):
    """False for a missing path and for a file deleted under a lingering mount (st_nlink 0, as a
    replaced /etc/resolv.conf can be): bwrap cannot bind those and fails the whole run on them."""
    try:
        return os.stat(path).st_nlink > 0
    except OSError:
        return False


def _etc_binds():
    binds = []
    for name in ETC:
        if _bindable(f"/etc/{name}"):
            binds += ["--ro-bind", f"/etc/{name}", f"/etc/{name}"]
    return binds


def _usr_links():
    out = []
    for name in USR_LINKS:
        host = f"/{name}"
        if os.path.islink(host):
            out += ["--symlink", os.readlink(host), host]
        else:
            out += ["--ro-bind-try", host, host]
    return out


def profile_dir(value):
    """The directory an LLVM_PROFILE_FILE pattern writes into (the pattern is a file name)."""
    return os.path.dirname(os.path.abspath(value)) if value else None


def bwrap_argv(command, *, root, work, binary, profile=None, x_socket=None, tty=False, shared_proc=False, bwrap=BWRAP,
               ro_binds=()):
    """`bwrap ... -- command`: `command[0]` must already be the sandbox path of the binary.

    root: scratch dir (rw); work: the cwd; binary: the host file shown as SANDBOX_BINARY;
    profile: host directory for instrumented-build profiles (rw); x_socket: the Xvfb socket file;
    tty: the process owns a pty (keep the controlling terminal, so no --new-session);
    shared_proc: host /proc and pid namespace (see the module docstring);
    ro_binds: directories below `root` shown read-only (an exported source tree, see private.py)."""
    argv = [bwrap, "--die-with-parent", "--unshare-ipc", "--unshare-uts", "--unshare-cgroup-try",
            "--cap-drop", "ALL", "--hostname", "pgo"]
    argv += [] if shared_proc else ["--unshare-pid"]
    if not tty:
        argv.append("--new-session")
    argv += ["--ro-bind", "/usr", "/usr", *_usr_links(), *_etc_binds()]
    argv += ["--ro-bind", "/proc", "/proc"] if shared_proc else ["--proc", "/proc"]
    argv += ["--dev", "/dev", "--size", str(TMP_BYTES), "--tmpfs", "/tmp"]
    # Binds below /tmp (root, profile, X socket) come after the tmpfs that would hide them.
    argv += ["--bind", root, root]
    for path in ro_binds:
        argv += ["--ro-bind", path, path]
    if profile:
        os.makedirs(profile, exist_ok=True)
        argv += ["--bind", profile, profile]
    if x_socket:
        argv += ["--bind", x_socket, x_socket]
    argv += ["--ro-bind", binary, SANDBOX_BINARY, "--setenv", "PATH", SANDBOX_PATH, "--chdir", work, "--"]
    return argv + list(command)


class Sandbox:
    """Wraps the argv of one pled invocation; `enabled=False` is the loud --no-sandbox mode."""

    def __init__(self, root, work, binary, enabled=True, profile_file=None, shared_proc=False):
        self.root, self.work, self.binary, self.enabled = root, work, binary, enabled
        self.shared_proc = shared_proc
        self.ro_binds = []  # read-only views of directories inside the scratch dir, added by train.py
        self.profile = profile_dir(profile_file)
        self.bwrap = find_bwrap() if enabled else None
        if not enabled:
            print("pgo: WARNING: --no-sandbox: Pled Harness runs model-chosen commands with YOUR privileges "
                  "and the real filesystem. Never record against a real model like this.", file=sys.stderr)
            return
        if shared_proc:
            print("pgo: WARNING: --shared-proc: the sandbox hides the files but shares the host pid namespace "
                  "(processes and their environments are visible). Replay only.", file=sys.stderr)
        self.check()

    def check(self):
        """Fails early and clearly when bwrap cannot build this sandbox here."""
        probe = bwrap_argv(["/usr/bin/true"], root=self.root, work=self.root, binary=self.binary,
                           shared_proc=self.shared_proc, bwrap=self.bwrap)
        result = subprocess.run(probe, capture_output=True, text=True, timeout=30)
        if result.returncode:
            hint = (" Inside another sandbox the kernel refuses a fresh /proc: run from a normal terminal, or "
                    "(replay only) pass --shared-proc." if "mount proc" in result.stderr else "")
            raise SandboxError(f"bwrap cannot start the sandbox: {result.stderr.strip()[-300:]}.{hint}")

    def command(self, args, x_socket=None, tty=False):
        """Full argv for `pled *args`."""
        if not self.enabled:
            return [self.binary, *args]
        return bwrap_argv([SANDBOX_BINARY, *args], root=self.root, work=self.work, binary=self.binary,
                          profile=self.profile, x_socket=x_socket, tty=tty, shared_proc=self.shared_proc,
                          bwrap=self.bwrap, ro_binds=self.ro_binds)
