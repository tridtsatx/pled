"""The anonymizer, on made-up data. python3 -m unittest (from scripts/pgo)"""

import json
import os
import tempfile
import unittest

import redact


def anonymizer(rules=(), **kw):
    handle = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False)
    json.dump({"version": 1, "rules": [{"find": f, "replace": r, "category": c} for f, r, c in rules]}, handle)
    handle.close()
    try:
        return redact.Anonymizer(handle.name, **kw)
    finally:
        os.unlink(handle.name)


class MapTest(unittest.TestCase):
    def test_literal_longest_first_case_sensitive_and_counted(self):
        a = anonymizer([("Ann", "Person1", "person"), ("Ann Lee", "Person2", "person"), ("srv-1", "host1.example", "host")])
        self.assertEqual(a.text("Ann Lee, Ann, ann, srv-1"), "Person2, Person1, ann, host1.example")
        self.assertEqual(dict(a.counts), {"person": 2, "host": 1})

    def test_a_replacement_is_not_rewritten_by_a_later_rule(self):
        a = anonymizer([("a", "bb", "x"), ("b", "c", "x")])
        self.assertEqual(a.text("ab"), "bbc")

    def test_wrong_version_is_refused(self):
        with tempfile.NamedTemporaryFile("w", suffix=".json") as handle:
            json.dump({"version": 2, "rules": []}, handle)
            handle.flush()
            with self.assertRaises(ValueError):
                redact.Anonymizer(handle.name)


class PatternTest(unittest.TestCase):
    def setUp(self):
        self.a = redact.Anonymizer(None)

    def test_secrets_of_known_formats(self):
        text = "key sk-abcdefghijklmnopqrstuvwx and ghp_" + "a" * 36 + " and eyJhbGciOiJIUzI1.eyJzdWIiOiIxMjM0.c2lnbmF0dXJl"
        out = self.a.text(text)
        self.assertEqual(out, "key <redacted-token> and <redacted-token> and <redacted-jwt>")

    def test_header_cookie_url_password_and_assignments(self):
        out = self.a.text("Authorization: Bearer abc.def\nCookie: sid=1; t=2\nhttps://bob:hunter22@git.example.org/r\npassword = s3cretvalue\n\"api_key\": \"zzzzzzzz\"")
        self.assertNotIn("abc.def", out)
        self.assertNotIn("sid=1", out)
        self.assertNotIn("hunter22", out)
        self.assertNotIn("s3cretvalue", out)
        self.assertNotIn("zzzzzzzz", out)
        self.assertIn("Authorization: <redacted-header-value>", out)
        self.assertIn("https://bob:<redacted>@git.example.org/r", out)

    def test_plain_numbers_and_booleans_after_a_token_name_stay(self):
        self.assertEqual(self.a.text("max_tokens: 4096, token = false"), "max_tokens: 4096, token = false")

    def test_emails_and_user_at_host_get_stable_placeholders(self):
        out = self.a.text("a@corp.org b@corp.org a@corp.org root@box-7 root@box-7.lan")
        self.assertEqual(out, "user1@example.com user2@example.com user1@example.com root@host1.example user3@example.com")

    def test_versions_and_scoped_packages_are_not_user_at_host(self):
        self.assertEqual(self.a.text("pkg@1.2.3 and @types/node"), "pkg@1.2.3 and @types/node")

    def test_mac_addresses_in_both_spellings(self):
        out = self.a.text("aa:bb:cc:dd:ee:ff AA-BB-CC-DD-EE-FF 11:22:33:44:55:66")
        self.assertEqual(out, "02:00:00:00:00:01 02:00:00:00:00:01 02:00:00:00:00:02")

    def test_public_addresses_are_replaced_private_ones_kept(self):
        out = self.a.text("8.8.8.8 10.1.2.3 192.168.0.9 127.0.0.1 8.8.8.8 1.1.1.1 255.255.255.0 2a00:1450:4001:81b::200e fe80::1 ::1 std::fmt")
        self.assertEqual(out, "192.0.2.1 10.1.2.3 192.168.0.9 127.0.0.1 192.0.2.1 192.0.2.2 255.255.255.0 2001:db8::1 fe80::1 ::1 std::fmt")

    def test_blobs_but_not_git_shas_or_paths(self):
        sha = "0123456789abcdef0123456789abcdef01234567"
        out = self.a.text(f"git show {sha}\nsha {sha}\n" + "crates/some-long-crate-name/src/some/deeply/nested/module/file.rs")
        self.assertIn(f"git show {sha}", out)
        self.assertIn("<redacted-blob-1>", out)  # no git context on the second line
        self.assertIn("crates/some-long-crate-name/src/some/deeply/nested/module/file.rs", out)
        self.assertEqual(self.a.text("QWxhZGRpbjpvcGVuIHNlc2FtZSBBbGFkZGluOm9wZW4gc2VzYW1lMTIzNDU2"), "<redacted-blob-2>")

    def test_idempotent(self):
        text = "a@corp.org 8.8.8.8 aa:bb:cc:dd:ee:ff root@box-7 sk-abcdefghijklmnopqrstuvwx"
        once = self.a.text(text)
        self.assertEqual(redact.Anonymizer(None).text(once), once)


class IdentityTest(unittest.TestCase):
    def test_home_paths_names_and_handles(self):
        a = redact.Anonymizer(None, identity=["alice"], extra_handles=["al1c3"], home="/home/alice")
        self.assertEqual(a.text("/home/alice/proj, alice, al1c3.dev"), "/home/user/proj, user, user.dev")
        self.assertEqual(a.counts["identity"], 3)

    def test_leaks_reports_categories_only_and_ignores_placeholders(self):
        a = anonymizer([("Zed Corp", "Org1", "person")], identity=["alice"], home="/home/alice")
        self.assertEqual(a.leaks("fine text, Org1, /home/user, user1@example.com"), [])
        self.assertEqual(sorted(a.leaks("Zed Corp and alice")), ["identity", "person"])

    def test_json_covers_keys_and_nested_values(self):
        a = redact.Anonymizer(None, identity=["alice"])
        self.assertEqual(a.json({"alice": ["alice", {"k": "x alice"}], "n": 3}), {"user": ["user", {"k": "x user"}], "n": 3})


if __name__ == "__main__":
    unittest.main()
