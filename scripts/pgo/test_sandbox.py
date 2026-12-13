"""The bwrap argv: what is bound, what is not. python3 -m unittest (from scripts/pgo)"""

import os
import tempfile
import unittest

import sandbox

ROOT, WORK, BINARY = "/tmp/pgo-t/", "/tmp/pgo-t/work", "/opt/some/pled-instrumented"


def argv(**kw):
    kw.setdefault("root", ROOT.rstrip("/"))
    return sandbox.bwrap_argv(["/opt/pled/pled", "run"], work=WORK, binary=BINARY, **kw)


def has(args, *seq):
    return any(args[i:i + len(seq)] == list(seq) for i in range(len(args)))


class BwrapArgvTest(unittest.TestCase):
    def test_system_is_read_only_and_scratch_is_the_only_rw_bind(self):
        args = argv()
        self.assertTrue(has(args, "--ro-bind", "/usr", "/usr"))
        self.assertEqual([args[i + 1] for i, a in enumerate(args) if a == "--bind"], ["/tmp/pgo-t"])
        self.assertTrue(has(args, "--ro-bind", BINARY, sandbox.SANDBOX_BINARY))
        self.assertTrue(has(args, "--chdir", WORK))
        self.assertEqual(args[-3:], ["--", "/opt/pled/pled", "run"][-3:])

    def test_private_tmp_comes_before_the_binds_below_it(self):
        args = argv()
        self.assertLess(args.index("--tmpfs"), args.index("--bind"))

    def test_owner_files_are_never_mentioned(self):
        text = " ".join(argv(profile=tempfile.mkdtemp()))
        for hidden in ("/home", "/root", "/mnt", "/media", "/sys", "/run"):
            self.assertNotIn(f" {hidden} ", f" {text} ")
        self.assertNotIn(f"--bind / ", text)
        self.assertNotIn("--ro-bind / ", text)

    def test_isolation_flags(self):
        args = argv()
        for flag in ("--die-with-parent", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--new-session"):
            self.assertIn(flag, args)
        self.assertNotIn("--unshare-net", args)  # the mock listens on host loopback
        self.assertTrue(has(args, "--proc", "/proc"))
        self.assertTrue(has(args, "--cap-drop", "ALL"))

    def test_tty_keeps_the_controlling_terminal(self):
        self.assertNotIn("--new-session", argv(tty=True))

    def test_profile_dir_is_bound_only_when_given(self):
        with tempfile.TemporaryDirectory() as tmp:
            profile = os.path.join(tmp, "raw")
            self.assertNotIn(profile, argv())
            self.assertTrue(has(argv(profile=profile), "--bind", profile, profile))
            self.assertTrue(os.path.isdir(profile))

    def test_profile_dir_comes_from_the_pattern(self):
        self.assertEqual(sandbox.profile_dir("/a/raw/pled-%p-%m.profraw"), "/a/raw")
        self.assertIsNone(sandbox.profile_dir(None))

    def test_x_socket_is_bound_only_when_given(self):
        self.assertNotIn(".X11-unix", " ".join(argv()))
        self.assertTrue(has(argv(x_socket="/tmp/.X11-unix/X7"), "--bind", "/tmp/.X11-unix/X7", "/tmp/.X11-unix/X7"))

    def test_shared_proc_binds_the_host_proc_and_keeps_the_pid_namespace(self):
        args = argv(shared_proc=True)
        self.assertTrue(has(args, "--ro-bind", "/proc", "/proc"))
        self.assertNotIn("--unshare-pid", args)
        self.assertNotIn("--proc", args)

    def test_etc_is_a_whitelist(self):
        args = argv()
        etc = [args[i + 2] for i, a in enumerate(args) if a == "--ro-bind" and args[i + 2].startswith("/etc")]
        self.assertTrue(set(etc) <= {f"/etc/{name}" for name in sandbox.ETC})
        self.assertNotIn("/etc", etc)

    def test_unsandboxed_mode_is_the_bare_command(self):
        box = sandbox.Sandbox(ROOT, WORK, BINARY, enabled=False)
        self.assertEqual(box.command(["tui"]), [BINARY, "tui"])

    def test_missing_bwrap_is_a_clear_error(self):
        original = sandbox.BWRAP
        sandbox.BWRAP = "/nonexistent/bwrap"
        try:
            old_path, os.environ["PATH"] = os.environ["PATH"], "/nonexistent"
            with self.assertRaises(sandbox.SandboxError) as caught:
                sandbox.find_bwrap()
            self.assertIn("--no-sandbox", str(caught.exception))
        finally:
            sandbox.BWRAP, os.environ["PATH"] = original, old_path


if __name__ == "__main__":
    unittest.main()
