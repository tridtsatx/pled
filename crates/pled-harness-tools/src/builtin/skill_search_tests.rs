use std::path::Path;
use std::sync::Arc;

use pled_harness_skills::SkillRegistry;
use serde_json::json;

use super::SkillSearchTool;
use crate::Tool;
use crate::builtin::skill::SkillTool;
use crate::test_support::{StubToolHost, stub_ctx};

fn write_skill(root: &Path, name: &str, description: &str, body: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n{body}"),
    )
    .unwrap();
}

fn registry(root: &Path) -> Arc<SkillRegistry> {
    write_skill(
        root,
        "git-commit",
        "Write conventional commit messages",
        "# Commit\nbody\n",
    );
    write_skill(
        root,
        "docker-deploy",
        "Build and deploy a container image",
        "# Deploy\nbody\n",
    );
    Arc::new(SkillRegistry::load(&[root.to_path_buf()]).0)
}

#[test]
fn skill_descriptions_do_not_recommend_an_unrelated_missing_tool() {
    let load = SkillTool::default();
    let search = SkillSearchTool::new(Arc::default());
    assert!(!load.description().contains("skill_search"));
    assert!(!search.description().contains("`skill`"));
}

#[tokio::test]
async fn search_lists_name_description_and_why() {
    let dir = tempfile::tempdir().unwrap();
    let tool = SkillSearchTool::new(registry(dir.path()));
    let ctx = stub_ctx(Arc::new(StubToolHost::default()));

    let empty = SkillSearchTool::new(Arc::default())
        .call(json!({"query": "commit"}), &ctx)
        .await
        .unwrap();
    assert!(empty.content.contains("No skills are available"));
    assert!(!empty.content.contains("Try other words"));

    let out = tool
        .call(json!({"query": "commit message"}), &ctx)
        .await
        .unwrap();
    assert!(out.content.starts_with("1 skills match"));
    assert!(
        out.content
            .contains("- git-commit: Write conventional commit messages [name: commit")
    );
    assert!(!out.content.contains("docker-deploy"));

    let none = tool
        .call(json!({"query": "kubernetes"}), &ctx)
        .await
        .unwrap();
    assert!(none.content.contains("No skill matches"));
    assert!(none.content.contains("2 skills searched"));

    let err = tool.call(json!({"query": "  "}), &ctx).await.unwrap_err();
    assert!(err.to_string().contains("cannot be empty"));
}

#[tokio::test]
async fn skill_tool_loads_an_outline_then_one_section() {
    let dir = tempfile::tempdir().unwrap();
    let big = format!(
        "Intro.\n# Alpha\n{}\n# Beta\nthe beta text\n",
        "filler ".repeat(100)
    );
    write_skill(dir.path(), "big", "A large skill", &big);
    let registry = Arc::new(SkillRegistry::load(&[dir.path().to_path_buf()]).0);
    let tool = SkillTool::new(registry, 16384).with_inline_bytes(100);
    let ctx = stub_ctx(Arc::new(StubToolHost::default()));

    let outline = tool.call(json!({"name": "big"}), &ctx).await.unwrap();
    assert!(outline.content.contains("- Alpha (") && outline.content.contains("- Beta ("));
    assert!(!outline.content.contains("the beta text"));
    assert_eq!(outline.title, "Skill big");

    let beta = tool
        .call(json!({"name": "big", "section": "beta"}), &ctx)
        .await
        .unwrap();
    assert_eq!(beta.content, "# Beta\nthe beta text\n");
    assert_eq!(beta.title, "Skill big / beta");

    let err = tool
        .call(json!({"name": "big", "section": "gamma"}), &ctx)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Alpha | Beta"));
}
