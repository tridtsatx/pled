//! `Request::ListSkills`: the session's skills as the client lists them.

use pled_harness_types::{
    Reply, SKILL_DESCRIPTION_MAX_CHARS, SKILL_WARNINGS_MAX, SKILLS_MAX_LISTED, SkillInfo,
};

/// Every field cut to the wire caps: names are kept whole (a cut name would
/// not resolve), descriptions and warnings are clipped.
pub(crate) fn reply(registry: &pled_harness_skills::SkillRegistry) -> Reply {
    let skills = registry
        .skills()
        .iter()
        .take(SKILLS_MAX_LISTED)
        .map(|skill| SkillInfo {
            name: skill.name.clone(),
            description: clip(&skill.description),
        })
        .collect();
    let warnings = registry
        .warnings()
        .iter()
        .take(SKILL_WARNINGS_MAX)
        .map(|w| clip(w))
        .collect();
    Reply::Skills { skills, warnings }
}

fn clip(text: &str) -> String {
    let flat = text.replace(['\r', '\n'], " ");
    flat.trim()
        .chars()
        .take(SKILL_DESCRIPTION_MAX_CHARS)
        .collect()
}

#[cfg(test)]
#[path = "skills_tests.rs"]
mod skills_tests;
