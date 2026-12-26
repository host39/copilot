import type { CallDecision, ToolStatus } from "@copilot/contracts";
import { Badge, type BadgeTone } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FileView } from "@web/components/Chat/FileView";
import { choose, readyDecisions } from "@web/components/Chat/messages";
import { ScheduleProposal } from "@web/components/Schedule/Proposal";
import type { ToolCall, ToolResult } from "@web/routes/chat/stream";
import { readProposal, type ScheduleContext } from "@web/routes/schedule/rules";
import { useEffect, useId, useRef, useState } from "react";
import { LuBell, LuChevronRight, LuLoaderCircle } from "react-icons/lu";

/**
 * How the cards name tools: titles from the stream, server names from the settings, and what a
 * schedule the assistant asks to create would run with.
 */
export type ToolNames = {
  /** Display titles by call id. */
  titles?: Record<string, string>;
  /** Tool server names by id. */
  servers?: ReadonlyMap<string, string>;
  /** The chat's model, persona, and `auto` tools, for the `schedule_prompt` card. */
  schedule?: ScheduleContext;
  /** The main thread, which never ends: nothing can be approved for all of it. */
  main?: boolean;
};

const STATUS_MAP: Record<ToolStatus, { label: string; tone: BadgeTone }> = {
  ok: { label: "Done", tone: "ok" },
  error: { label: "Failed", tone: "danger" },
  denied: { label: "Denied", tone: "warn" },
  cancelled: { label: "Cancelled", tone: "neutral" },
  timeout: { label: "Timed Out", tone: "danger" },
};

/**
 * Where a tool call stands: its result's status, else its approval, else running (while the run
 * goes on) or without a result.
 */
export function callStatus(call: ToolCall, result: ToolResult | undefined, running = false) {
  if (result) return STATUS_MAP[result.status];
  if (call.approval === "pending") return { label: "Needs Approval", tone: "warn" as const };
  if (call.approval === "denied") return STATUS_MAP.denied;
  if (running) return { label: "Running", tone: "neutral" as const };
  return { label: "No Result", tone: "neutral" as const };
}

/** A tool result's text; its images and files show under the calls instead. */
export function resultText(result: ToolResult): string {
  return result.content.flatMap((item) => (item.type === "text" ? [item.text] : [])).join("\n");
}

/** Arguments as the cards show them: parsed JSON indented, raw text as it came. */
export function argumentText(value: unknown): string {
  return typeof value === "string" ? value : JSON.stringify(value, null, 2);
}

/** The tool's title and where it comes from ("Weather forecast", "from Weather"). */
export function toolLabel(call: ToolCall, names: ToolNames): { title: string; source: string } {
  const title = names.titles?.[call.callId] || call.toolName;
  if (call.serverId === null) return { title, source: "Built-in" };
  return { title, source: names.servers?.get(call.serverId) ?? "Tool Server" };
}

/** One call in a group's summary line: "used echo", "echo failed", "running add". */
export function callPhrase(
  call: ToolCall,
  result: ToolResult | undefined,
  running: boolean,
  title: string
): string {
  if (result) {
    switch (result.status) {
      case "ok":
        return `used ${title}`;
      case "error":
        return `${title} failed`;
      case "timeout":
        return `${title} timed out`;
      case "denied":
        return `${title} denied`;
      case "cancelled":
        return `${title} cancelled`;
    }
  }
  if (call.approval === "pending") return `${title} needs approval`;
  if (call.approval === "denied") return `${title} denied`;
  return running ? `running ${title}` : `called ${title}`;
}

/** The summary line of consecutive tool calls ("Used echo, used add"). */
export function activityLabel(
  calls: ToolCall[],
  results: ReadonlyMap<string, ToolResult>,
  running: boolean,
  names: ToolNames
): string {
  const text = calls
    .map((call) =>
      callPhrase(call, results.get(call.callId), running, toolLabel(call, names).title)
    )
    .join(", ");
  // A sentence that starts with a verb gets a capital; a tool's own name keeps its spelling.
  return /^(used|running|called) /.test(text) ? text.charAt(0).toUpperCase() + text.slice(1) : text;
}

function Arguments({ call }: { call: ToolCall }) {
  return (
    <>
      <p className="text-xs text-muted">Arguments</p>
      <pre className="max-h-64 overflow-auto rounded-lg bg-surface p-2 font-mono text-[0.8125rem] whitespace-pre-wrap">
        {argumentText(call.arguments)}
      </pre>
    </>
  );
}

type ToolCardProps = ToolNames & {
  call: ToolCall;
  result: ToolResult | undefined;
  /** The run that made the call is still going. */
  running?: boolean;
};

/** A tool call: title, server, and status, with the arguments and result folded away. */
export function ToolCard({ call, result, running = false, ...names }: ToolCardProps) {
  const status = callStatus(call, result, running);
  const { title, source } = toolLabel(call, names);
  const text = result ? resultText(result) : "";
  return (
    <details className="rounded-lg border border-line bg-canvas text-sm">
      <summary className="flex min-h-9 cursor-pointer items-center gap-2 px-2.5 py-1.5 pointer-coarse:min-h-10">
        <span className="min-w-0 flex-1 truncate">
          <span className="font-medium">{title}</span>
          <span className="ml-2 text-xs text-muted">{source}</span>
        </span>
        <Badge tone={status.tone}>{status.label}</Badge>
      </summary>
      <div className="space-y-2 border-t border-line px-2.5 py-2">
        <Arguments call={call} />
        {call.denyReason ? (
          <p className="text-xs text-muted">{`Reason: ${call.denyReason}`}</p>
        ) : null}
        {result ? (
          <>
            <p className="text-xs text-muted">Result</p>
            {text ? (
              <pre className="max-h-64 overflow-auto rounded-lg bg-surface p-2 font-mono text-[0.8125rem] whitespace-pre-wrap">
                {text}
              </pre>
            ) : null}
            {result.truncated ? (
              <p className="text-xs text-muted">The result is shortened here.</p>
            ) : null}
          </>
        ) : null}
      </div>
    </details>
  );
}

type ToolGroupProps = ToolNames & {
  /** Consecutive tool calls of one answer. */
  calls: ToolCall[];
  results: ReadonlyMap<string, ToolResult>;
  /** The run that made the calls is still going. */
  running?: boolean;
};

/** The images and files the calls returned, which stay in sight while the calls are folded. */
function Returned({ calls, results }: Pick<ToolGroupProps, "calls" | "results">) {
  const items = calls.flatMap((call) =>
    (results.get(call.callId)?.content ?? []).flatMap((item) => {
      if (item.type === "image") return [{ fileId: item.fileId, name: "Image", image: true }];
      return item.type === "file" ? [{ fileId: item.fileId, name: item.name, image: false }] : [];
    })
  );
  if (items.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-2">
      {items.map((item) => (
        <FileView key={item.fileId} {...item} />
      ))}
    </div>
  );
}

/**
 * Consecutive tool calls folded into one muted line ("Used echo, used add"); a tap shows each
 * call's card with its arguments and result.
 */
export function ToolGroup({ calls, results, running = false, ...names }: ToolGroupProps) {
  const busy = running && calls.some((call) => !results.has(call.callId));
  const waiting = calls.some((call) => !results.has(call.callId) && call.approval === "pending");
  return (
    <>
      <details className="group/tools">
        <summary className="activity-line">
          {busy && !waiting ? (
            <LuLoaderCircle aria-hidden className="size-4 shrink-0 animate-spin" />
          ) : null}
          {waiting ? <LuBell aria-hidden className="size-4 shrink-0 text-warn" /> : null}
          <span className="truncate">{activityLabel(calls, results, running, names)}</span>
          <LuChevronRight
            aria-hidden
            className="size-4 shrink-0 transition-transform group-open/tools:rotate-90"
          />
        </summary>
        <div className="mt-1 mb-2 space-y-1.5 border-l border-line pl-3">
          {calls.map((call) => (
            <ToolCard
              key={call.callId}
              call={call}
              result={results.get(call.callId)}
              running={running}
              {...names}
            />
          ))}
        </div>
      </details>
      <Returned calls={calls} results={results} />
    </>
  );
}

type Choice = "once" | "chat" | "deny";

const CHOICE_LABEL: Record<Choice, string> = {
  once: "Approved Once",
  chat: "Approved for This Thread",
  deny: "Denied",
};

function ApprovalCard({
  call,
  choice,
  busy,
  onChoose,
  names,
}: {
  call: ToolCall;
  choice: Choice | undefined;
  busy: boolean;
  onChoose: (choice: Choice, reason: string) => void;
  names: ToolNames;
}) {
  const [reason, setReason] = useState("");
  const id = useId();
  const { title, source } = toolLabel(call, names);
  const proposal = readProposal(call);
  return (
    <li className="space-y-2 rounded-lg border border-attention bg-canvas p-3.5 text-sm">
      <p className="flex items-center gap-2 font-display font-semibold">
        <LuBell aria-hidden className="size-4 shrink-0 text-warn" />
        Needs Approval
      </p>
      {proposal ? (
        <ScheduleProposal proposal={proposal} context={names.schedule} />
      ) : (
        <>
          <p className="break-words">
            Run <strong>{approvalTitle(call, title)}</strong>
            {call.serverId === null ? null : ` on ${source}`}, with
          </p>
          <pre className="max-h-64 overflow-auto rounded-lg bg-surface p-2 font-mono text-[0.8125rem] whitespace-pre-wrap">
            {argumentText(call.arguments)}
          </pre>
        </>
      )}
      {choice ? (
        <p className="flex items-center gap-2">
          <Badge tone={choice === "deny" ? "warn" : "ok"}>{CHOICE_LABEL[choice]}</Badge>
          {busy ? null : (
            <button
              type="button"
              className="text-link text-xs"
              onClick={() => onChoose(choice, "")}
            >
              Change
            </button>
          )}
        </p>
      ) : (
        <>
          <label htmlFor={id} className="field-label">
            Reason for Denying (Optional)
          </label>
          <input
            id={id}
            value={reason}
            onChange={(event) => setReason(event.target.value)}
            maxLength={500}
            className="field-input mt-0"
          />
          <div className="flex flex-wrap gap-2 max-sm:*:flex-1 max-sm:*:min-w-fit">
            <Button disabled={busy} onClick={() => onChoose("once", "")}>
              Approve
            </Button>
            {call.serverId !== null && !names.main ? (
              <Button variant="secondary" disabled={busy} onClick={() => onChoose("chat", "")}>
                Approve for This Thread
              </Button>
            ) : null}
            <Button variant="secondary" disabled={busy} onClick={() => onChoose("deny", reason)}>
              Deny
            </Button>
          </div>
        </>
      )}
    </li>
  );
}

type ApprovalPanelProps = ToolNames & {
  calls: ToolCall[];
  /** Sends the decisions; resolves `false` when the server refused them. */
  onDecide: (decisions: CallDecision[]) => Promise<boolean>;
};

function approvalTitle(call: ToolCall, title: string): string {
  return title === call.toolName ? title : `${title} (${call.toolName})`;
}

/** What a screen reader hears when an answer stops for approvals ("Tool approval needed: ..."). */
export function approvalNote(calls: ToolCall[], names: ToolNames): string {
  const titles = calls.map((call) => approvalTitle(call, toolLabel(call, names).title));
  return `Tool approval needed: ${titles.join(", ")}.`;
}

/** Whether moving focus would take it from a field the user is typing in. */
function typing(element: Element | null): boolean {
  if (!(element instanceof HTMLElement)) return false;
  return element.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(element.tagName);
}

/**
 * The approval cards of an answer that waits: Approve, Approve for This Thread (not in
 * a main thread), or Deny with an
 * optional reason, per call. The decisions go together once every call has one (the server takes
 * them only together); a choice can change until then.
 */
export function ApprovalPanel({ calls, onDecide, ...names }: ApprovalPanelProps) {
  const [choices, setChoices] = useState<
    Record<string, { choice: Choice; decision: CallDecision }>
  >({});
  const [busy, setBusy] = useState(false);

  async function pick(call: ToolCall, choice: Choice, reason: string) {
    const current = choices[call.callId];
    // Choosing a call's choice again takes it back ("Change").
    const next = { ...choices };
    if (current?.choice === choice && reason === "") delete next[call.callId];
    else next[call.callId] = { choice, decision: choose(call, choice, reason) };
    setChoices(next);
    const decisions = readyDecisions(
      calls,
      Object.fromEntries(Object.entries(next).map(([key, value]) => [key, value.decision]))
    );
    if (!decisions) return;
    setBusy(true);
    const ok = await onDecide(decisions);
    setBusy(false);
    if (!ok) setChoices({});
  }

  // The answer stopped for the user: announce it, and put focus on the first Approve unless the
  // user is typing elsewhere.
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    if (typing(document.activeElement)) return;
    panel.current?.querySelector("button")?.focus({ preventScroll: true });
  }, []);

  const decided = calls.filter((call) => choices[call.callId]).length;
  return (
    <section ref={panel} aria-label="Tool Approvals" className="space-y-2">
      <p role="alert" className="sr-only">
        {approvalNote(calls, names)}
      </p>
      <ul className="space-y-2">
        {calls.map((call) => (
          <ApprovalCard
            key={call.callId}
            call={call}
            choice={choices[call.callId]?.choice}
            busy={busy}
            names={names}
            onChoose={(choice, reason) => void pick(call, choice, reason)}
          />
        ))}
      </ul>
      {calls.length > 1 ? (
        <p className="text-xs text-muted">{`${decided} of ${calls.length} decided. The answer continues once every call is decided.`}</p>
      ) : null}
    </section>
  );
}
