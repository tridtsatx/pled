//! Fixtures shared by the tests of this crate.

use std::path::Path;

use crate::SkillRegistry;

/// `<root>/<name>/SKILL.md` with the given description and body.
pub fn write_skill(root: &Path, name: &str, description: &str, body: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n{body}"),
    )
    .unwrap();
}

pub fn registry(root: &Path) -> SkillRegistry {
    SkillRegistry::load(&[root.to_path_buf()]).0
}

/// A skill set with distinct topics, for ranking tests.
pub fn fixture(root: &Path) {
    write_skill(
        root,
        "git-commit",
        "Write conventional commit messages and commit staged changes",
        "# Commit\nUse conventional commits.\n## Message format\nfeat: ...\n",
    );
    write_skill(
        root,
        "code-review",
        "Review a pull request for bugs and style problems",
        "# Review\nRead the diff.\n## Checklist\nTests, naming.\n",
    );
    write_skill(
        root,
        "docker-deploy",
        "Build and deploy a container image to the registry",
        "# Deploy\nBuild the image.\n## Rollback\nRedeploy the last tag.\n",
    );
    write_skill(
        root,
        "debugging",
        "Systematic debugging of failing tests and crashes",
        "# Debugging\nReproduce first.\n## Bisecting\nUse git bisect.\n",
    );
    write_skill(
        root,
        "release-notes",
        "Draft release notes from merged changes",
        "# Notes\nGroup by type.\n",
    );
}
