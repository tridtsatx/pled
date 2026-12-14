//! The `## Skills` section of the system prompt: a small, budgeted set.
//!
//! Listed: pinned skills (the user's, then the project's), then the most
//! used ones, while the whole section fits `budget_tokens` (chars / 4, the
//! estimate used everywhere in pled) and `max_listed` entries. Every other
//! skill is reached with `skill_search`. Built-in skills are listed only when pinned. A registry that fits whole is listed
//! whole, so a handful of skills needs no search at all.

use std::fmt::Write as _;

use crate::{Skill, SkillRegistry};

/// Characters of one description in the listing.
const DESCRIPTION_MAX_CHARS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListingLimits {
    /// Hard cap of the rendered section, in estimated tokens.
    pub budget_tokens: usize,
    /// Hard cap of the listed entries.
    pub max_listed: usize,
    /// Most-used skills listed after the pins.
    pub auto_pinned: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedSkill {
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillListing {
    pub entries: Vec<ListedSkill>,
    /// Skills left out: found by `skill_search` only.
    pub hidden: usize,
}

fn tokens(chars: usize) -> usize {
    chars.div_ceil(4)
}

const FOOTER: &str = " more skills: use `skill_search`, then `skill`.\n";

fn footer_chars(hidden: usize) -> usize {
    hidden
        .checked_ilog10()
        .map_or(0, |digits| digits as usize + 1 + FOOTER.chars().count())
}

impl ListedSkill {
    fn new(skill: &Skill) -> Self {
        Self {
            name: skill.name.clone(),
            description: flat(&skill.description),
        }
    }

    fn line_chars(&self) -> usize {
        "- : \n".len() + self.name.chars().count() + self.description.chars().count()
    }
}

fn flat(description: &str) -> String {
    let one_line = description.replace(['\r', '\n'], " ");
    one_line
        .trim()
        .chars()
        .take(DESCRIPTION_MAX_CHARS)
        .collect()
}

impl SkillListing {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.hidden == 0
    }

    /// Entries alone, for a caller without the search tool.
    pub fn render_entries(&self) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            let _ = writeln!(out, "- {}: {}", entry.name, entry.description);
        }
        out
    }

    /// The section body (without its `## Skills` heading).
    pub fn render(&self) -> String {
        let mut out = self.render_entries();
        if self.hidden > 0 {
            let _ = write!(out, "{}{FOOTER}", self.hidden);
        }
        out
    }
}

impl SkillRegistry {
    /// Built-in skills stay out of the always-sent prompt unless pinned; they are
    /// still found by `skill_search`.
    fn listable(&self, skill: &Skill) -> bool {
        !skill.is_bundled() || self.pinned().contains(&skill.name)
    }

    /// The listing for the system prompt under `limits`.
    pub fn listing(&self, limits: ListingLimits) -> SkillListing {
        let listable: Vec<&Skill> = self.skills().iter().filter(|s| self.listable(s)).collect();
        let total = listable.len();
        if total <= limits.max_listed {
            let entries: Vec<_> = listable.iter().copied().map(ListedSkill::new).collect();
            let whole_chars = entries.iter().map(ListedSkill::line_chars).sum();
            if tokens(whole_chars) <= limits.budget_tokens {
                return SkillListing { entries, hidden: 0 };
            }
        }
        // Even a footer-only listing must fit. Never emit a partial tool name.
        if tokens(footer_chars(total)) > limits.budget_tokens {
            return SkillListing::default();
        }

        let mut picked: Vec<ListedSkill> = Vec::new();
        let mut chars = 0;
        let used = self.most_used(limits.auto_pinned);
        for name in self.pinned().iter().chain(&used) {
            if picked.len() == limits.max_listed {
                break;
            }
            if picked.iter().any(|entry| entry.name == *name) {
                continue;
            }
            let Some(candidate) = self
                .get(name)
                .filter(|s| self.listable(s))
                .map(ListedSkill::new)
            else {
                continue;
            };
            // Reserve the footer for what the pick leaves out.
            let reserve = footer_chars(total - picked.len() - 1);
            let next = chars + candidate.line_chars();
            if tokens(next + reserve) > limits.budget_tokens {
                break;
            }
            chars = next;
            picked.push(candidate);
        }
        picked.sort_by(|a, b| a.name.cmp(&b.name));
        let hidden = total - picked.len();
        SkillListing {
            entries: picked,
            hidden,
        }
    }
}
