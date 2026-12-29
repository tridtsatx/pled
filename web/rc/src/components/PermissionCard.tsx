import { useState } from "react";
import { AlertTriangleIcon, InfoIcon } from "./PledIcons";
import type { PermissionDecision, PermissionRequest } from "../protocol/types";
import type { PermissionExplanation } from "../state/sessionReducer";
import { DiffView, looksLikeUnifiedDiff } from "./DiffView";

const RISK_STYLES: Record<string, string> = {
  safe: "border-ok/35 bg-ok-soft text-ok",
  low: "border-accent-line bg-accent-soft text-accent-text",
  confirm: "border-warn/35 bg-warn-soft text-warn",
  catastrophic: "border-danger/40 bg-danger-soft text-danger",
};

export function PermissionCard({
  request,
  explanation,
  onReply,
  onExplain,
}: {
  request: PermissionRequest;
  explanation?: PermissionExplanation;
  onReply: (permissionId: string, decision: PermissionDecision, reason?: string) => void;
  onExplain: (permissionId: string) => void;
}) {
  const [reason, setReason] = useState("");
  const [showDeny, setShowDeny] = useState(false);
  const [explainAsked, setExplainAsked] = useState(false);
  const isDiff = looksLikeUnifiedDiff(request.detail);

  return (
    <div className="max-w-full min-w-0 overflow-hidden rounded-md border border-warn/40 bg-raised p-3">
      <div className="flex flex-wrap items-center gap-2">
        <AlertTriangleIcon size={15} className="shrink-0 text-warn" />
        <span className="text-[13px] font-semibold text-strong">Permission required</span>
        {request.risk && (
          <span
            className={`inline-flex h-5 items-center rounded-sm border px-[7px] font-mono text-[10.5px] uppercase ${RISK_STYLES[request.risk] ?? RISK_STYLES.confirm}`}
          >
            {request.risk}
          </span>
        )}
        <span className="ml-auto max-w-full truncate font-mono text-[11px] text-dim">{request.agent_name}</span>
      </div>

      <div className="mt-2 font-mono text-[12.5px] break-words text-strong">{request.title}</div>
      {request.detail && (
        <div className="mt-2 max-h-60 max-w-full overflow-auto rounded-md border border-line">
          {isDiff ? (
            <DiffView text={request.detail} filePath={request.title} />
          ) : (
            <pre className="m-0 max-w-full overflow-x-auto bg-side p-2.5 font-mono text-[12px] leading-[19px] text-fg whitespace-pre-wrap break-words">
              {request.detail}
            </pre>
          )}
        </div>
      )}

      {explanation && (
        <div className="mt-2.5 rounded-sm border border-line bg-surface px-3 py-2 text-[12px] text-fg">
          <div className="mb-1 flex items-center gap-1.5 font-mono text-[11px] text-cyan">
            <InfoIcon size={12} />
            <span>Explanation</span>
            {explanation.level && <span className="uppercase text-dim">({explanation.level})</span>}
          </div>
          <p className="m-0 leading-relaxed whitespace-pre-wrap break-words">{explanation.text}</p>
        </div>
      )}

      {showDeny && (
        <div className="mt-2.5 flex flex-col gap-2 sm:flex-row">
          <input
            type="text"
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            placeholder="Optional denial reason sent to the model…"
            className="h-10 min-w-0 flex-1 rounded-sm border border-line2 bg-surface2 px-2.5 text-[16px] text-strong placeholder:text-faint sm:h-7 sm:px-2 sm:text-[13px]"
          />
          <button
            type="button"
            onClick={() => onReply(request.id, "deny", reason)}
            className="tap h-11 shrink-0 rounded-md border border-danger/45 bg-danger-soft px-4 text-[13px] font-medium text-danger hover:border-danger sm:h-7 sm:px-3 sm:text-[12px]"
          >
            Confirm Deny
          </button>
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2 sm:gap-1.5">
        <button
          type="button"
          onClick={() => onReply(request.id, "allow_once")}
          className="tap h-11 rounded-md bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong sm:h-7 sm:px-3 sm:text-[12px]"
        >
          Allow once
        </button>
        <button
          type="button"
          onClick={() => onReply(request.id, "allow_session")}
          className="tap h-10 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:text-[12px]"
        >
          Allow session
        </button>
        {request.project_rule && (
          <button
            type="button"
            onClick={() => onReply(request.id, "allow_project")}
            title={`Persist rule: ${request.project_rule}`}
            className="tap h-10 rounded-md border border-accent-line bg-accent-soft px-3 text-[12.5px] text-accent-text hover:bg-hover sm:h-7 sm:text-[12px]"
          >
            Allow project
          </button>
        )}
        {!showDeny && (
          <button
            type="button"
            onClick={() => setShowDeny(true)}
            className="tap h-10 rounded-md border border-danger/45 bg-transparent px-3 text-[12.5px] text-danger hover:border-danger hover:bg-danger-soft sm:h-7 sm:text-[12px]"
          >
            Deny
          </button>
        )}
        {!explanation && (
          <button
            type="button"
            disabled={explainAsked}
            onClick={() => {
              setExplainAsked(true);
              onExplain(request.id);
            }}
            className="tap inline-flex h-10 items-center gap-1 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-dim hover:border-faint hover:bg-hover hover:text-strong disabled:opacity-50 sm:ml-auto sm:h-7 sm:px-2.5 sm:text-[12px]"
          >
            <InfoIcon size={13} />
            {explainAsked ? "Explaining…" : "Explain"}
          </button>
        )}
      </div>
    </div>
  );
}
