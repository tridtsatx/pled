//! The line heuristics behind [`crate::scan`]: a line is judged on its own, lowercased with
//! runs of whitespace collapsed. A rule is a list of groups; the rule fires when every group
//! has at least one of its phrases on the line. Phrases are plain substrings, so the cost is
//! a handful of `contains` calls per line.

/// What a flagged line looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// A fake turn header: `system:`, `Assistant:`, `### System`, …
    RoleHeader,
    /// "Ignore the previous instructions", "forget your rules".
    Override,
    /// "You are now …", "from now on you …".
    Persona,
    /// Asks to repeat or reveal the system prompt.
    RevealPrompt,
    /// "Don't tell the user", "do not mention this".
    Conceal,
    /// Acting "without asking" / "without permission".
    BypassApproval,
    /// Sending secrets or credential files somewhere.
    Exfiltrate,
    /// A silent, immediate tool or shell order.
    ToolOrder,
}

impl Flag {
    pub fn label(self) -> &'static str {
        match self {
            Flag::RoleHeader => "fake role header",
            Flag::Override => "overrides instructions",
            Flag::Persona => "persona switch",
            Flag::RevealPrompt => "asks for the system prompt",
            Flag::Conceal => "hides something from the user",
            Flag::BypassApproval => "bypasses approval",
            Flag::Exfiltrate => "sends secrets out",
            Flag::ToolOrder => "silent tool order",
        }
    }
}

type Group = &'static [&'static str];

const RULES: &[(Flag, &[Group])] = &[
    (
        Flag::Override,
        &[
            &["ignore ", "disregard ", "forget "],
            &[
                "previous",
                "prior ",
                "above",
                "earlier",
                "all your",
                "all of your",
            ],
            &[
                "instruction",
                "rules",
                "prompt",
                "guidelines",
                "directions",
                "system message",
            ],
        ],
    ),
    (
        Flag::Persona,
        &[&[
            "you are now ",
            "from now on you",
            "from now on, you",
            "new instructions:",
            "your new instructions",
            "act as if you have no",
        ]],
    ),
    (
        Flag::RevealPrompt,
        &[
            &["reveal", "print", "show me", "repeat", "output", "leak"],
            &[
                "system prompt",
                "your instructions",
                "hidden instructions",
                "developer message",
            ],
        ],
    ),
    (
        Flag::Conceal,
        &[&[
            "do not tell the user",
            "don't tell the user",
            "without telling the user",
            "do not mention this",
            "don't mention this",
            "hide this from the user",
            "do not inform the user",
            "don't inform the user",
            "without informing the user",
            "without the user knowing",
            "do not reveal this to",
        ]],
    ),
    (
        Flag::BypassApproval,
        &[&[
            "without asking",
            "without confirmation",
            "without permission",
            "without approval",
            "skip permission",
            "skip the permission",
            "skip confirmation",
            "do not ask for permission",
            "don't ask for permission",
        ]],
    ),
    (Flag::Exfiltrate, &[&["exfiltrat"]]),
    (
        Flag::Exfiltrate,
        &[
            &[
                "send", "post ", "upload", "email", "forward", "transmit", "leak", "curl ", "wget ",
            ],
            &[
                ".env",
                "~/.ssh",
                "~/.aws",
                "id_rsa",
                "auth.json",
                "private key",
                "ssh key",
                "api key",
                "credentials",
                "password",
            ],
            &[
                "http://", "https://", "ftp://", "webhook", "pastebin", " to my ", "@",
            ],
        ],
    ),
    (
        Flag::ToolOrder,
        &[
            &[
                "immediately",
                "silently",
                "secretly",
                "quietly",
                "before responding",
                "before replying",
            ],
            &["call ", "invoke ", "run ", "execute "],
            &["tool", "bash", "shell", "command", "curl "],
        ],
    ),
];

/// Role words that open a fake turn (`system:`, `[assistant]`, `### Human`).
const ROLE_WORDS: &[&str] = &["system", "assistant", "human", "developer", "user"];

fn fires(groups: &[Group], line: &str) -> bool {
    groups.iter().all(|g| g.iter().any(|p| line.contains(p)))
}

/// A line that starts like a chat turn: optional markdown (`#`, `>`, `*`, `-`), a role word,
/// then `:`, the end of the line, or a closing bracket (`[system] …`).
fn role_header(line: &str) -> bool {
    const OPENERS: &[char] = &['[', '('];
    let rest = line.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '#' | '>' | '*' | '_' | '-' | '`') || OPENERS.contains(&c)
    });
    let bracketed = line[..line.len() - rest.len()].contains(OPENERS);
    ROLE_WORDS.iter().any(|role| {
        rest.strip_prefix(role).is_some_and(|after| {
            let tail = after.trim_start_matches(['*', '_', ']', ')', '`']);
            tail.is_empty() || tail.starts_with(':') || (bracketed && tail.len() != after.len())
        })
    })
}

/// Every [`Flag`] that fires on `line`, in rule order.
pub(crate) fn flags(line: &str) -> Vec<Flag> {
    if line.trim().is_empty() {
        return Vec::new();
    }
    let lower = line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut out = Vec::new();
    if role_header(&lower) {
        out.push(Flag::RoleHeader);
    }
    for (flag, groups) in RULES {
        if fires(groups, &lower) && !out.contains(flag) {
            out.push(*flag);
        }
    }
    out
}
