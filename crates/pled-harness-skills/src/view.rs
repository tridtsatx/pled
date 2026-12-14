//! What loading a skill hands the model: a small body whole, a large one as
//! front matter plus an outline, and any one section on request.

use crate::sections::{self, Section, clip_bytes};
use crate::{SkillError, SkillRegistry, parse_frontmatter, split_frontmatter_text};

const TRUNCATION_MARKER: &str = "\n\n[... truncated ...]";
/// Front matter shown in an outline, and the text before the first heading.
const FRONT_MATTER_MAX: usize = 1_000;
const PREAMBLE_MAX: usize = 1_200;
/// Headings named in a "no such section" error.
const AVAILABLE_MAX: usize = 20;

/// Size limits of one skill load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadLimits {
    /// Cap of any one returned body or section.
    pub max_bytes: usize,
    /// Bodies up to this size (and bodies without headings) come back whole;
    /// larger ones come back as an outline.
    pub inline_bytes: usize,
}

/// `body` cut to `max` bytes, with the marker when something was cut.
pub(crate) fn clip_with_marker(body: &str, max: usize) -> String {
    let cut = clip_bytes(body, max);
    if cut.len() == body.len() {
        body.to_owned()
    } else {
        format!("{cut}{TRUNCATION_MARKER}")
    }
}

/// `text` through the content scanner, then cut to `max` bytes. A scan that changed anything
/// says so in a first line that counts against `max`.
pub(crate) fn scanned_clip(text: &str, max: usize) -> String {
    let scanned = pled_harness_scan::scan(text);
    match scanned.note() {
        Some(note) => {
            let body = clip_with_marker(&scanned.text, max.saturating_sub(note.len() + 1));
            format!("{note}\n{body}")
        }
        None => clip_with_marker(&scanned.text, max),
    }
}

/// [`scanned_clip`] without the note: a part of an outline, whose lines are annotated in place.
fn part(text: &str, max: usize) -> String {
    clip_with_marker(&pled_harness_scan::scan(text).text, max)
}

impl SkillRegistry {
    pub(crate) fn dir_name(&self, name: &str) -> String {
        self.get(name)
            .and_then(|s| s.dir.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// The whole `SKILL.md` of `name`.
    pub(crate) fn read(&self, name: &str) -> Result<String, SkillError> {
        let skill = self.get(name).ok_or_else(|| {
            let available = if self.skills().is_empty() {
                "(none)".to_string()
            } else {
                self.skills()
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            SkillError::NotFound {
                name: name.to_string(),
                available,
            }
        })?;
        if let Some(content) = skill.embedded {
            return Ok(content.to_owned());
        }
        crate::read_skill(&skill.path).map_err(|source| SkillError::Io {
            name: name.to_string(),
            path: skill.path.clone(),
            source,
        })
    }

    /// The text a `skill` call returns.
    ///
    /// * `section` given: that section of the body, cut at `max_bytes`.
    /// * a body within `inline_bytes`, or without headings: the body, cut at
    ///   `max_bytes`.
    /// * otherwise: the front matter, the text before the first heading and
    ///   the outline with section sizes, each part bounded.
    pub fn open(
        &self,
        name: &str,
        section: Option<&str>,
        limits: LoadLimits,
    ) -> Result<String, SkillError> {
        let content = self.read(name)?;
        let clean = content.strip_prefix('\u{feff}').unwrap_or(&content);
        let (_, _, body) = parse_frontmatter(clean, &self.dir_name(name));
        let secs = sections::sections(body);

        if let Some(wanted) = section.map(str::trim).filter(|w| !w.is_empty()) {
            let found =
                sections::find(&secs, wanted).ok_or_else(|| SkillError::SectionNotFound {
                    name: name.to_owned(),
                    section: wanted.to_owned(),
                    available: available(&secs),
                })?;
            return Ok(scanned_clip(
                &body[found.start..found.end],
                limits.max_bytes,
            ));
        }
        if body.len() <= limits.inline_bytes || secs.is_empty() {
            return Ok(scanned_clip(body, limits.max_bytes));
        }
        Ok(render_outline(name, clean, body, &secs, limits))
    }
}

fn available(secs: &[Section]) -> String {
    if secs.is_empty() {
        return "(none: the skill has no headings)".to_owned();
    }
    let mut names: Vec<String> = secs
        .iter()
        .take(AVAILABLE_MAX)
        .map(|s| pled_harness_scan::neutralize(&s.heading))
        .collect();
    if secs.len() > AVAILABLE_MAX {
        names.push("...".to_owned());
    }
    names.join(" | ")
}

fn render_outline(
    name: &str,
    clean: &str,
    body: &str,
    secs: &[Section],
    limits: LoadLimits,
) -> String {
    let mut out = format!(
        "Skill `{name}` is large ({} B): its outline follows. Load one section with \
         skill(name=\"{name}\", section=\"<heading>\"); a section is cut at {} B.\n",
        body.len(),
        limits.max_bytes
    );
    if let Some((front, _)) = split_frontmatter_text(clean) {
        out.push_str("\n--- front matter\n");
        out.push_str(&part(front.trim_end(), FRONT_MATTER_MAX));
        out.push_str("\n---\n");
    }
    let first = secs.first().map_or(body.len(), |s| s.start);
    let preamble = body[..first].trim();
    if !preamble.is_empty() {
        out.push('\n');
        out.push_str(&part(preamble, PREAMBLE_MAX));
        out.push('\n');
    }
    out.push_str("\nSections:\n");
    out.push_str(&sections::render_outline(secs));
    out
}
