//! Built-in skills shipped inside the binary and loaded on demand via `skill`.

use crate::{SEARCH_HEADINGS_MAX, Skill, SkillRegistry, parse_frontmatter, sections};

const BUNDLED_SKILLS: &[(&str, &str)] = &[
    (
        "office-documents",
        include_str!("../bundled/office-documents/SKILL.md"),
    ),
    ("bug-report", include_str!("../bundled/bug-report/SKILL.md")),
    (
        "adapt-plugin",
        include_str!("../bundled/adapt-plugin/SKILL.md"),
    ),
    (
        "media-generation",
        include_str!("../bundled/media-generation/SKILL.md"),
    ),
];

impl SkillRegistry {
    /// Registry containing the built-in skills bundled with Pled Harness.
    ///
    /// User and project skills shadow bundled ones by name when layered via
    /// [`SkillRegistry::layered_over`], and global/project `disable` lists can
    /// turn any bundled skill off.
    pub fn bundled() -> Self {
        let mut skills: Vec<Skill> = BUNDLED_SKILLS
            .iter()
            .map(|(dir_name, raw)| {
                let (name, description, body) = parse_frontmatter(raw, dir_name);
                let headings = sections::sections(body)
                    .into_iter()
                    .take(SEARCH_HEADINGS_MAX)
                    .map(|s| {
                        pled_harness_scan::neutralize(&s.heading)
                            .chars()
                            .take(sections::HEADING_MAX_CHARS)
                            .collect()
                    })
                    .collect();
                Skill {
                    name: pled_harness_scan::neutralize(&name),
                    description: pled_harness_scan::scan(&description).text,
                    dir: std::path::PathBuf::new(),
                    path: std::path::PathBuf::new(),
                    headings,
                    embedded: Some(raw),
                }
            })
            .collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            skills,
            ..Self::default()
        }
    }
}

#[cfg(test)]
#[path = "bundled_tests.rs"]
mod bundled_tests;
