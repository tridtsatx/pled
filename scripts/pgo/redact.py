"""Anonymizer for text taken from real sessions (python3 stdlib only).

Three passes, in this order, every one deterministic and consistent (the same original gets the
same placeholder everywhere, so a replayed session stays coherent):

  1. the owner's redact map, `{"version":1,"rules":[{"find","replace","category"}]}`: literal,
     case-sensitive, longest `find` first;
  2. patterns for what a map cannot list: secrets of known formats (API keys, tokens, JWTs,
     private keys, `Authorization:`/cookie values, passwords in URLs and in `password=...`),
     emails, `user@host`, MAC addresses, public IPv4/IPv6 addresses, long hex/base64 blobs;
  3. the identity of whoever runs the converter: $USER, the home directory, `git config
     user.name/email` and the extra handles given by the caller.

`counts` says how many replacements each category made; it never holds a value. `leaks` is the
last gate: it reports the map's `find` strings and identity terms still present in a text, and a
caller that writes anything must have it come back empty.
"""

import collections
import ipaddress
import json
import os
import re

# Private and special ranges stay as they are: they carry no identity and the sessions' commands
# rely on them (loopback, a LAN gateway).
KEEP_V4 = [ipaddress.ip_network(n) for n in (
    "0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12",
    "192.0.0.0/24", "192.0.2.0/24", "192.168.0.0/16", "198.18.0.0/15", "198.51.100.0/24",
    "203.0.113.0/24", "224.0.0.0/3",
)]
# RFC 5737 documentation space: three /24s, 253 hosts each.
DOC_V4 = ("192.0.2.", "198.51.100.", "203.0.113.")
PUBLIC_V6 = ipaddress.ip_network("2000::/3")
DOC_V6 = ipaddress.ip_network("2001:db8::/32")

SECRET_PATTERNS = [
    ("secret", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----", re.S), "<redacted-private-key>"),
    ("jwt", re.compile(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}"), "<redacted-jwt>"),
    ("secret", re.compile(
        r"\b(?:sk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}"
        r"|glpat-[A-Za-z0-9_-]{16,}|xox[abprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|ASIA[0-9A-Z]{16}"
        r"|AIza[0-9A-Za-z_-]{30,}|npm_[A-Za-z0-9]{30,}|hf_[A-Za-z0-9]{30,}|sk_(?:live|test)_[A-Za-z0-9]{16,})"), "<redacted-token>"),
]
# `Authorization: Bearer x`, `Cookie: a=b; c=d`, `-H "X-Api-Key: x"`: the header name stays.
HEADER = re.compile(r"(?i)\b(authorization|proxy-authorization|cookie|set-cookie|x-api-key|x-auth-token)(\s*[:=]\s*)([^\r\n\"']+)")
URL_PASSWORD = re.compile(r"(?i)\b([a-z][a-z0-9+.-]*://[^\s/:@\"']+):([^\s/@\"']+)@")
ASSIGNED = re.compile(r"(?i)\b((?:[a-z0-9_.-]*)(?:password|passwd|passphrase|secret|api[_-]?key|access[_-]?key|auth[_-]?token|token)[a-z0-9_]*)([\"']?[ \t]*[=:][ \t]*)(?![<\[{$])([\"']?)([^\s\"',;&)}\]]{4,})")
EMAIL = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b")
OWN_EMAIL = re.compile(r"user\d+@example\.com")
# `root@mkit-ol`: the host has a letter first (so `pkg@1.2.3` is left alone) and no TLD (emails went first).
USER_HOST = re.compile(r"\b([A-Za-z_][A-Za-z0-9_.-]*)@([A-Za-z][A-Za-z0-9-]*(?:\.[A-Za-z0-9-]+)*)\b")
MAC = re.compile(r"(?<![0-9A-Fa-f:-])[0-9A-Fa-f]{2}(?:[:-][0-9A-Fa-f]{2}){5}(?![0-9A-Fa-f:-])")
IPV4 = re.compile(r"(?<![\w.])(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\.(?:25[0-5]|2[0-4]\d|1?\d?\d)){3}(?![\w]|\.\d)")
IPV6 = re.compile(r"(?<![\w:.])(?:[0-9A-Fa-f]{0,4}:){2,7}[0-9A-Fa-f]{0,4}(?![\w:])")
HEX_BLOB = re.compile(r"(?<![0-9A-Za-z])[0-9A-Fa-f]{40,}(?![0-9A-Za-z])")
B64_BLOB = re.compile(r"(?<![0-9A-Za-z+/=_-])[A-Za-z0-9+/]{40,}={0,2}(?![0-9A-Za-z+/_-])")
GIT_CONTEXT = re.compile(r"(?i)(?:\bgit\b|\bcommit\b|\brev\b|\bHEAD\b|\bmerge\b|\bcherry-pick\b|\bcheckout\b|\bparent\b|\btag\b|\bshow\b)[^\n]{0,40}$")


# Fragments of what the pattern pass produces, for `leaks`.
GENERATED = ("user", "example.com", ".example", "<redacted", "192.0.2.", "198.51.100.", "203.0.113.", "2001:db8",
             "02:00:00:00", "/home/user", "-blob-")


class Anonymizer:
    def __init__(self, map_file=None, identity=(), extra_handles=(), home=None):
        self.rules = []
        if map_file:
            with open(map_file) as handle:
                data = json.load(handle)
            if data.get("version") != 1:
                raise ValueError("redact map: unsupported version")
            self.rules = sorted(((r["find"], r["replace"], r.get("category", "map")) for r in data["rules"] if r["find"]),
                                key=lambda rule: -len(rule[0]))
        self.identity = self._identity_rules(identity, extra_handles, home)
        self.counts = collections.Counter()
        self.seen = collections.defaultdict(dict)  # kind -> original -> placeholder
        self.placeholders = {r[1] for r in self.rules} | {r[1] for r in self.identity} | set(GENERATED)

    @staticmethod
    def _identity_rules(identity, handles, home):
        """(find, replace, "identity") for the owner: home paths first, then the bare names."""
        rules, names = [], set()
        for value in (home, os.path.expanduser("~")):
            if value and value != "/":
                rules.append((value.rstrip("/"), "/home/user", "identity"))
                names.add(os.path.basename(value.rstrip("/")))
        names.update(identity)
        names.update(handles)
        rules += [(name, "user", "identity") for name in names if len(name) >= 3]
        return sorted(set(rules), key=lambda rule: -len(rule[0]))

    def _count(self, category, n=1):
        self.counts[category] += n

    def _placeholder(self, kind, original, make):
        known = self.seen[kind]
        if original not in known:
            known[original] = make(len(known) + 1)
        return known[original]

    # -- pass 1 ----------------------------------------------------------------------------

    def _apply_rules(self, text, rules):
        """Literal, longest first; one scan so a replacement is never rewritten again."""
        if not rules or not text:
            return text
        by_find = {find: (replace, category) for find, replace, category in rules}
        pattern = _compiled(tuple(by_find))

        def sub(match):
            replace, category = by_find[match.group(0)]
            self._count(category)
            return replace

        return pattern.sub(sub, text)

    # -- pass 2 ----------------------------------------------------------------------------

    def _patterns(self, text):
        for category, pattern, placeholder in SECRET_PATTERNS:
            text = pattern.sub(lambda m, c=category, p=placeholder: self._hit(c, p), text)
        text = HEADER.sub(lambda m: m.group(1) + m.group(2) + self._hit("header", "<redacted-header-value>"), text)
        text = URL_PASSWORD.sub(lambda m: m.group(1) + ":" + self._hit("url_password", "<redacted>") + "@", text)
        text = ASSIGNED.sub(self._assigned, text)
        text = EMAIL.sub(self._email, text)
        text = USER_HOST.sub(self._user_host, text)
        text = MAC.sub(lambda m: self._known("mac", m.group(0).lower().replace("-", ":"), lambda n: f"02:00:00:00:{n >> 8 & 255:02x}:{n & 255:02x}"), text)
        text = IPV4.sub(self._ipv4, text)
        text = IPV6.sub(self._ipv6, text)
        text = HEX_BLOB.sub(self._hex_blob, text)
        return B64_BLOB.sub(self._b64_blob, text)

    def _hit(self, category, placeholder):
        self._count(category)
        return placeholder

    def _known(self, category, original, make):
        self._count(category)
        return self._placeholder(category, original, make)

    def _email(self, match):
        if OWN_EMAIL.fullmatch(match.group(0)) or match.group(0).lower().endswith(".example"):
            return match.group(0)
        return self._known("email", match.group(0).lower(), lambda n: f"user{n}@example.com")

    def _user_host(self, match):
        host = match.group(2).lower()
        if host == "example.com" or host.endswith(".example"):  # our own placeholders
            return match.group(0)
        return match.group(1) + "@" + self._known("userhost", host, lambda n: f"host{n}.example")

    def _assigned(self, match):
        value = match.group(4)
        if value.startswith("<redacted") or value.isdigit() or value in ("true", "false", "null", "None", "none", "yes", "no"):
            return match.group(0)
        self._count("assigned_secret")
        return f"{match.group(1)}{match.group(2)}{match.group(3)}<redacted-value>"

    def _ipv4(self, match):
        text = match.group(0)
        try:
            address = ipaddress.IPv4Address(text)
        except ValueError:
            return text
        if any(address in network for network in KEEP_V4) or text.startswith("255."):
            return text

        def make(n):
            return f"{DOC_V4[(n - 1) // 253 % 3]}{(n - 1) % 253 + 1}"

        return self._known("ipv4", text, make)

    def _ipv6(self, match):
        text = match.group(0)
        try:
            address = ipaddress.IPv6Address(text)
        except ValueError:
            return text
        if address not in PUBLIC_V6 or address in DOC_V6:
            return text
        return self._known("ipv6", str(address), lambda n: f"2001:db8::{n:x}")

    def _hex_blob(self, match):
        text = match.group(0)
        before = match.string[max(0, match.start() - 60):match.start()].split("\n")[-1]
        if len(text) in (40, 64) and GIT_CONTEXT.search(before):
            return text
        return self._known("blob", text, lambda n: f"<redacted-blob-{n}>")

    def _b64_blob(self, match):
        text = match.group(0)
        if not (re.search(r"[0-9]", text) and re.search(r"[a-z]", text) and re.search(r"[A-Z]", text)):
            return text
        return self._known("blob", text, lambda n: f"<redacted-blob-{n}>")

    # -- the whole thing ---------------------------------------------------------------------

    def text(self, value):
        if not isinstance(value, str) or not value:
            return value
        value = self._apply_rules(value, self.rules)
        value = self._patterns(value)
        return self._apply_rules(value, self.identity)

    def json(self, node):
        """Every string inside a JSON-like value, keys included."""
        if isinstance(node, str):
            return self.text(node)
        if isinstance(node, list):
            return [self.json(item) for item in node]
        if isinstance(node, dict):
            return {self.text(key): self.json(value) for key, value in node.items()}
        return node

    def leaks(self, text):
        """The terms the map and the identity pass would still replace in `text` (an empty list
        means clean). A term that is a substring of a placeholder is not reported."""
        found = []
        for find, _, category in [*self.rules, *self.identity]:
            if find in text and not any(find in placeholder for placeholder in self.placeholders):
                found.append(category)
        return found


_PATTERNS = {}


def _compiled(finds):
    if finds not in _PATTERNS:
        _PATTERNS[finds] = re.compile("|".join(re.escape(find) for find in sorted(finds, key=len, reverse=True)))
    return _PATTERNS[finds]
