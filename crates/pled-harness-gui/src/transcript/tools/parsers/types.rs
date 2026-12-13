//! Pure view-model types produced by structured command output parsers.

/// Recognized command families that map to structured renderers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandKind {
    CargoTest,
    CargoDiagnostics,
    GitStatus,
    GitLog,
    GitDiff,
    Pytest,
    JsTest,
    Plain,
}

/// Unified parsed output dispatched to structured command views.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutput {
    Tests(TestRunView),
    Diagnostics(DiagnosticsView),
    GitStatus(GitStatusView),
    GitLog(GitLogView),
    GitDiff(GitDiffView),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TestCaseStatus {
    Passed,
    Failed,
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCaseItem {
    pub name: String,
    pub status: TestCaseStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestGroup {
    pub name: String,
    pub total_count: usize,
    pub passed_count: usize,
    pub failed_count: usize,
    pub ignored_count: usize,
    pub tests: Vec<TestCaseItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestFailure {
    pub name: String,
    pub location: Option<String>,
    pub expected: Option<String>,
    pub received: Option<String>,
    pub message: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRunView {
    pub runner: String,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub duration: Option<String>,
    pub truncated: bool,
    pub failures: Vec<TestFailure>,
    pub groups: Vec<TestGroup>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiagnosticLevel {
    Error,
    Warning,
    Note,
    Help,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetMark {
    pub from_col: usize,
    pub to_col: usize,
    pub label: Option<String>,
    pub is_primary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetLine {
    pub line_number: Option<usize>,
    pub text: String,
    pub marks: Vec<SnippetMark>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticSnippet {
    pub lines: Vec<SnippetLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticItem {
    pub level: DiagnosticLevel,
    pub code: Option<String>,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub snippet: Option<DiagnosticSnippet>,
    pub notes: Vec<String>,
    pub helps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticsView {
    pub note: Option<String>,
    pub duration: Option<String>,
    pub error_count: usize,
    pub warning_count: usize,
    pub truncated: bool,
    pub items: Vec<DiagnosticItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitPathStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Untracked,
}

impl GitPathStatus {
    pub fn short_code(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::TypeChanged => "T",
            Self::Unmerged => "U",
            Self::Untracked => "?",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatusEntry {
    pub status: GitPathStatus,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatusView {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<GitStatusEntry>,
    pub unstaged: Vec<GitStatusEntry>,
    pub untracked: Vec<GitStatusEntry>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommitItem {
    pub hash: String,
    pub subject: String,
    pub refs: Vec<String>,
    pub author: Option<String>,
    pub date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLogView {
    pub commits: Vec<GitCommitItem>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiffFile {
    pub path: String,
    pub patch: String,
    pub is_new: bool,
    pub is_deleted: bool,
    pub is_binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiffView {
    pub files: Vec<GitDiffFile>,
    pub truncated: bool,
}
