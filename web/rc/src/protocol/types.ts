/**
 * Exact TypeScript mirror of `pled-harness-types` wire protocol v39.
 * Verified directly against `crates/pled-harness-types/src/protocol/{request,reply,event,session}.rs`.
 */

export const PROTOCOL_VERSION = 39;
export const UPLOAD_CHUNK_BYTES = 384 * 1024;
export const MAX_UPLOAD_BYTES = 100 * 1024 * 1024;
export const MAX_FILES_PER_MESSAGE = 16;
export const SESSION_SEARCH_MIN_CHARS = 3;
export const SNIPPET_MATCH_START = "\u0001";
export const SNIPPET_MATCH_END = "\u0002";

export type ClientFrontend = "gui" | "acp" | "run" | "remote";
export type Mode = "build" | "auto" | "plan" | "bypass";
export type WebAllowedMode = Mode;
export const WEB_ALLOWED_MODES: readonly WebAllowedMode[] = ["build", "auto", "plan", "bypass"];

export type Effort = "low" | "medium" | "high" | "xhigh" | "max";
export const ALL_EFFORTS: readonly Effort[] = ["low", "medium", "high", "xhigh", "max"];

export type ToastLevel = "info" | "success" | "warn" | "error";
export type RiskLevel = "safe" | "low" | "confirm" | "catastrophic";
export type ExplainLevel = "none" | "low" | "medium" | "high" | "catastrophic";
export type PermissionDecision = "allow_once" | "allow_session" | "allow_project" | "deny";
export type ToolStatus = "running" | "ok" | "error" | "backgrounded" | "denied";
export type AgentKind = "main" | "sub";
export type AgentStatus =
  | "idle"
  | "thinking"
  | "running_tool"
  | "waiting_approval"
  | "waiting_parent"
  | "finished"
  | "failed"
  | "stopped";
export type TaskStatus = "running" | "completed" | "failed" | "killed";
export type PlanStatus = "pending" | "active" | "done" | "cancelled";
export type SessionStatusKind = "idle" | "working" | "needs_input" | "done";
export type FileKind =
  | "text"
  | "pdf"
  | "docx"
  | "pptx"
  | "xlsx"
  | "image"
  | "video"
  | "audio"
  | "archive"
  | "binary"
  | "dir";

export interface ModelRoute {
  provider: string;
  model: string;
}

export interface ModelInfo {
  route: ModelRoute;
  display_name: string;
  context_window?: number;
  supports_reasoning?: boolean;
  supports_vision?: boolean;
  supports_audio?: boolean;
  supported_efforts?: Effort[];
  max_output?: number;
  kind?: string;
  tier?: "nano" | "flash" | "standard" | "frontier";
}

export interface SessionMeta {
  id: string;
  name?: string;
  cwd: string;
  git_branch?: string;
  git_dirty?: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  model: ModelRoute;
  effort: Effort;
  mode: Mode;
  first_prompt?: string;
  zdr?: boolean;
  pinned?: boolean;
  parent_session?: string;
  branched_from_seq?: number;
}

export interface SessionCursor {
  updated_at_ms: number;
  id: string;
}

export interface AgentCursor {
  live: boolean;
  id: string;
}

export interface SessionSearchHit {
  meta: SessionMeta;
  snippet: string;
}

export interface AgentInfo {
  id: string;
  name: string;
  kind: AgentKind;
  status: AgentStatus;
  activity?: string;
  started_at_ms: number;
  finished_at_ms?: number;
  tokens_in: number;
  tokens_out: number;
  model: ModelRoute;
  effort: Effort;
  parent?: string;
  summary?: string;
  error?: string;
}

export interface TaskProgress {
  current?: number;
  total?: number;
  percent?: number;
  message?: string;
  source: "reported" | "parsed" | "measured";
  updated_at_ms: number;
}

export interface TaskInfo {
  id: string;
  session: string;
  owner: string;
  label: string;
  command: string;
  cwd: string;
  status: TaskStatus;
  backgrounded: boolean;
  exit_code?: number;
  started_at_ms: number;
  ended_at_ms?: number;
  progress?: TaskProgress;
  warnings: number;
  errors: number;
  output_path: string;
  output_bytes: number;
  acked: boolean;
  timed_out?: boolean;
}

export interface PlanItem {
  id: string;
  content: string;
  status: PlanStatus;
  progress?: number;
}

export interface Plan {
  version: number;
  items: PlanItem[];
}

export interface UsageTotals {
  input: number;
  output: number;
  reasoning: number;
  cache_read: number;
  cache_write: number;
  turns: number;
  warm_pings: number;
  cost_usd?: number;
  estimated_api_cost_usd?: number;
  unpriced_requests?: number;
  context_tokens: number;
  context_window?: number;
  started_at_ms: number;
  last_activity_ms: number;
}

export interface PermissionRequest {
  id: string;
  asking_agent: string;
  agent_name: string;
  call_id: string;
  tool: string;
  title: string;
  detail: string;
  risk?: RiskLevel;
  created_at_ms: number;
  project_rule?: string;
}

export interface QuestionOption {
  label: string;
  description?: string;
  recommended?: boolean;
}

export interface Question {
  id: string;
  asking_agent: string;
  agent_name: string;
  call_id: string;
  header: string;
  question: string;
  options: QuestionOption[];
  multi_select?: boolean;
  created_at_ms: number;
}

export interface QuestionAnswer {
  selected: number[];
  free_text?: string;
  cancelled: boolean;
}

export interface ImageRef {
  hash: string;
  mime: string;
  width?: number;
  height?: number;
  name?: string;
}

export interface FileRef {
  path: string;
  name: string;
  size: number;
  kind: FileKind;
}

export type FileAttachment =
  | { kind: "path"; path: string }
  | { kind: "upload"; hash: string; name: string };

export interface UploadProgress {
  received: number;
  done: boolean;
  upload?: string;
}

export interface DiffStat {
  added: number;
  removed: number;
}

export type AgentReply =
  | { outcome: "answered"; text: string }
  | { outcome: "unanswered" }
  | { outcome: "failed" }
  | { outcome: "cancelled" };

export interface TranscriptItemBase {
  seq: number;
  agent: string;
  ts_ms: number;
}

export type TranscriptItem = TranscriptItemBase &
  (
    | { kind: "user"; text: string }
    | { kind: "assistant"; text: string; complete: boolean }
    | { kind: "reasoning"; text: string; complete: boolean }
    | {
        kind: "tool_call";
        call_id: string;
        name: string;
        title: string;
        intent?: string;
        status: ToolStatus;
        preview: string;
        diff?: DiffStat;
        duration_ms?: number;
        task?: string;
      }
    | { kind: "notice"; level: ToastLevel; text: string }
    | ({ kind: "permission" } & PermissionRequest)
    | { kind: "question"; question: Question; answer?: QuestionAnswer }
    | { kind: "images"; images: ImageRef[] }
    | { kind: "files"; files: FileRef[] }
    | {
        kind: "bash_command";
        command: string;
        output: string;
        exit_code?: number;
        truncated: boolean;
      }
    | {
        kind: "agent_message";
        subagent: string;
        subagent_name: string;
        direction: "to_subagent" | "question";
        text: string;
        reply?: AgentReply;
      }
  );

export interface SessionSnapshot {
  meta: SessionMeta;
  agents: AgentInfo[];
  next_agent?: AgentCursor;
  plan: Plan;
  tasks: TaskInfo[];
  usage: UsageTotals;
  transcript: TranscriptItem[];
  has_more_history: boolean;
  pending_permissions: PermissionRequest[];
  pending_questions: Question[];
  turn_active: boolean;
  active_turn?: string;
  terminal_turn?: string;
  terminal_error?: string;
  seq: number;
}

export type Attach =
  | { kind: "new"; cwd: string; model?: ModelRoute; effort?: Effort; mode?: Mode }
  | { kind: "resume"; session: string }
  | { kind: "latest"; cwd: string };

export type RequestPayload =
  | {
      type: "hello";
      client_id: string;
      app_version: string;
      protocol: number;
      frontend?: ClientFrontend;
    }
  | ({ type: "attach" } & Attach)
  | { type: "detach" }
  | {
      type: "user_message";
      text: string;
      message_id?: string;
      files?: FileAttachment[];
    }
  | {
      type: "upload_chunk";
      sha256: string;
      name: string;
      size: number;
      offset: number;
      upload?: string;
      data: string;
    }
  | { type: "interrupt" }
  | { type: "interrupt_all" }
  | {
      type: "permission_reply";
      permission: string;
      decision: PermissionDecision;
      reason?: string;
    }
  | { type: "explain_permission"; permission: string }
  | ({ type: "set_model" } & ModelRoute)
  | { type: "set_effort"; effort: Effort }
  | { type: "set_mode"; mode: WebAllowedMode }
  | { type: "stop_agent"; agent: string }
  | { type: "kill_task"; task: string }
  | { type: "ack_task"; task: string }
  | { type: "get_snapshot" }
  | { type: "get_agents"; after: AgentCursor }
  | { type: "get_history"; agent: string; before_seq?: number; limit: number }
  | { type: "get_task_output"; task: string; tail_lines: number }
  | { type: "list_sessions"; limit: number; cwd?: string; before?: SessionCursor }
  | { type: "delete_session"; session: string }
  | { type: "archive_session"; session: string; archived: boolean }
  | { type: "pin_session"; session: string; pinned: boolean }
  | { type: "rename_session"; session: string; name?: string }
  | {
      type: "clone_session";
      session: string;
      upto_item_seq?: number | null;
      exclusive?: boolean;
      name?: string;
    }
  | { type: "search_sessions"; query: string; limit: number; cwd?: string }
  | { type: "list_models" }
  | { type: "refresh_models" }
  | { type: "ping" }
  | { type: "answer_question"; question: string; answer: QuestionAnswer };

export type Reply =
  | { type: "ok" }
  | { type: "error"; message: string }
  | { type: "no_model" }
  | { type: "busy"; sessions: number; turns: number; tasks: number; monitors: number }
  | { type: "hello"; daemon_version: string; protocol: number; pid: number; host_name?: string }
  | ({ type: "attached" } & SessionSnapshot)
  | ({ type: "snapshot" } & SessionSnapshot)
  | { type: "agents"; agents: AgentInfo[]; next?: AgentCursor }
  | { type: "history"; agent: string; items: TranscriptItem[]; has_more: boolean }
  | { type: "task_output"; task: string; lines: string[]; total_lines: number }
  | { type: "sessions"; sessions: SessionMeta[]; cwd?: string; before?: SessionCursor; next?: SessionCursor }
  | { type: "session_deleted"; session: string }
  | { type: "session_archived"; meta: SessionMeta }
  | { type: "session_pinned"; meta: SessionMeta }
  | { type: "session_renamed"; meta: SessionMeta }
  | { type: "session_cloned"; meta: SessionMeta }
  | { type: "session_search"; query: string; cwd?: string; hits: SessionSearchHit[]; failed?: string }
  | { type: "models"; models: ModelInfo[] }
  | { type: "pong" }
  | ({ type: "upload" } & UploadProgress);

export type TurnStop =
  | { kind: "completed" }
  | { kind: "interrupted" }
  | { kind: "failed"; message: string };

export type DaemonEvent =
  | ({ type: "session_updated" } & SessionMeta)
  | { type: "turn_started"; agent: string; turn: string }
  | { type: "turn_ended"; agent: string; turn: string; stop: TurnStop }
  | ({ type: "item_added" } & TranscriptItem)
  | ({ type: "item_updated" } & TranscriptItem)
  | { type: "text_delta"; agent: string; item_seq: number; text: string }
  | { type: "reasoning_delta"; agent: string; item_seq: number; text: string }
  | { type: "tool_output"; agent: string; item_seq: number; text: string }
  | ({ type: "permission_requested" } & PermissionRequest)
  | { type: "permission_resolved"; permission: string; decision: PermissionDecision; reason?: string }
  | { type: "permission_explained"; permission: string; text: string; level?: ExplainLevel }
  | ({ type: "plan_updated" } & Plan)
  | ({ type: "agent_added" } & AgentInfo)
  | ({ type: "agent_updated" } & AgentInfo)
  | ({ type: "task_added" } & TaskInfo)
  | ({ type: "task_updated" } & TaskInfo)
  | ({ type: "usage_updated" } & UsageTotals)
  | { type: "toast"; level: ToastLevel; title: string; detail?: string }
  | { type: "daemon_shutting_down" }
  | ({ type: "question_asked" } & Question)
  | { type: "question_resolved"; question: string; answer: QuestionAnswer }
  | { type: "resync"; reason?: string }
  | { type: "models_updated"; models: ModelInfo[] }
  | { type: "session_status"; session: string; status: SessionStatusKind }
  | { type: "context_cleared" }
  | { type: "provider_wait"; agent: string; wait?: { reason?: string; retry_in_ms?: number } };

export type ServerMessage =
  | { channel: "reply"; id: number; reply: Reply }
  | { channel: "event"; seq: number; event: DaemonEvent }
  | { channel: "resync"; current_seq?: number };

export function sessionTitle(meta: SessionMeta): string {
  if (meta.name && meta.name.trim()) return meta.name.trim();
  if (meta.first_prompt && meta.first_prompt.trim()) {
    const words = meta.first_prompt.trim().split(/\s+/).slice(0, 6).join(" ");
    return words.length > 44 ? `${words.slice(0, 43)}…` : words;
  }
  return "new session";
}

export function isAgentLive(status: AgentStatus): boolean {
  return (
    status === "idle" ||
    status === "thinking" ||
    status === "running_tool" ||
    status === "waiting_approval" ||
    status === "waiting_parent"
  );
}

export function isAgentActive(status: AgentStatus): boolean {
  return (
    status === "thinking" ||
    status === "running_tool" ||
    status === "waiting_approval" ||
    status === "waiting_parent"
  );
}

export function clampEffort(effort: Effort, supported?: Effort[]): Effort {
  if (!supported || supported.length === 0) return effort;
  if (supported.includes(effort)) return effort;
  const rank = (e: Effort) => ALL_EFFORTS.indexOf(e);
  const target = rank(effort);
  const lower = [...supported].filter((e) => rank(e) < target).sort((a, b) => rank(b) - rank(a));
  if (lower.length > 0) return lower[0];
  return [...supported].sort((a, b) => rank(a) - rank(b))[0];
}
