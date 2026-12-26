import type {
  AnswerSource,
  CallDecision,
  HistorySummaryResponse,
  ReportOutcome,
} from "@copilot/contracts";
import { copyText } from "@web/clipboard";
import Button from "@web/components/Button/Button";
import { AnswerInfo } from "@web/components/Chat/AnswerInfo";
import { FileView } from "@web/components/Chat/FileView";
import { Drawing } from "@web/components/Chat/ImageView";
import { Markdown } from "@web/components/Chat/Markdown";
import {
  CONTINUE_TEXT,
  continueReason,
  editWarning,
  keyRejected,
  lastAnswer,
  laterCount,
  messageText,
  VOICE_MESSAGE,
} from "@web/components/Chat/messages";
import { withoutReferences, withSourceNames } from "@web/components/Chat/references";
import { SummaryCard } from "@web/components/Chat/Summary";
import { OfferedThreads } from "@web/components/Chat/Threads";
import { ApprovalPanel, ToolGroup, type ToolNames } from "@web/components/Chat/ToolCard";
import { type Used, usedIn, usedNothing } from "@web/components/Chat/used";
import { AudioPart } from "@web/components/Chat/Voice";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Menu, type MenuItem } from "@web/components/Menu/Menu";
import { useEncrypted, useManages } from "@web/hooks/useEncryption";
import { toolResults } from "@web/routes/chat/settings";
import {
  DRAFT_ID,
  isQuestion,
  pendingCalls,
  reportOf,
  type ToolCall,
  type ToolResult,
  type ViewMessage,
} from "@web/routes/chat/stream";
import path, { link } from "@web/routes/path";
import { messageAnchor } from "@web/routes/search/highlight";
import { plural } from "@web/routes/settings/format";
import { Fragment, lazy, memo, type ReactNode, Suspense, useId, useState } from "react";
import {
  LuBrain,
  LuCalendarClock,
  LuCheck,
  LuChevronRight,
  LuCopy,
  LuEllipsis,
  LuFileText,
  LuGitFork,
  LuMessageSquare,
  LuPencil,
  LuRefreshCw,
  LuRotateCcw,
} from "react-icons/lu";
import { Link } from "react-router-dom";

export { messageText } from "@web/components/Chat/messages";

const loadSources = () => import("@web/components/Sources/Sources");
const SourcedText = BUILD_RAG
  ? lazy(async () => ({ default: (await loadSources()).SourcedText }))
  : null;
const SourceList = BUILD_RAG
  ? lazy(async () => ({ default: (await loadSources()).SourceList }))
  : null;

/** What the user can do with the conversation while no turn runs. */
export type ListActions = {
  /** Edits a user message and sends it again; `false` when the server refused. */
  edit: (message: ViewMessage, text: string) => Promise<boolean>;
  regenerate: () => void;
  retry: () => void;
  /** Sends "Continue." after an answer that stopped at a limit. */
  continue: (text: string) => void;
  decide: (messageId: string, decisions: CallDecision[]) => Promise<boolean>;
};

/** What an answer's menu offers besides Copy, running turn or not. */
export type AnswerMenu = {
  /** Starts a thread with a copy of this one up to the answer (of a main thread, its last turn). */
  fork: (messageId: string) => void;
  /** Opens a new memory with the answer's text; missing while memory is off. */
  remember?: (text: string) => void;
};

type MessageListProps = ToolNames & {
  messages: ViewMessage[];
  /** Messages a run is writing now. */
  writing?: ReadonlySet<string>;
  /** A run is going: tool calls without a result are running. */
  running?: boolean;
  /** The first message the model saw; earlier ones are marked as not sent. */
  windowStartId?: string | null;
  /** `undefined` while a turn runs. */
  actions?: ListActions;
  menu?: AnswerMenu;
  /** What stands in for the earlier messages in requests, if anything. */
  summary?: HistorySummaryResponse | null;
  /** The chat, while memory is on: answers show the memories they used. */
  memoryChatId?: string;
  /** The message to open at (a search result's), which a summary must not hide. */
  target?: string;
  /** What shows between the messages, by when it began (the threads started from a main thread). */
  between?: Between[];
  /** The chat has messages before these, and reads more of them. */
  earlier?: { busy: boolean; load: () => void };
};

export type Between = { key: string; at: string; node: ReactNode };

/** A user message's text: a soft rounded bubble at the right, as typed. */
function Bubble({ children }: { children: ReactNode }) {
  return (
    <div className="flex justify-end">
      <div className="max-w-[85%] rounded-lg bg-raised px-3 py-2 text-[0.9375rem] leading-[1.65] break-words whitespace-pre-wrap text-fg">
        {children}
      </div>
    </div>
  );
}

/** A small muted action under a message (copy, edit, regenerate). */
function Action({
  label,
  onClick,
  disabled,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      title={label}
      className="quiet-button disabled:opacity-40"
    >
      {children}
    </button>
  );
}

function CopyAction({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <Action
      label={copied ? "Copied" : "Copy"}
      onClick={() => {
        void copyText(text).then((done) => {
          if (!done) return;
          setCopied(true);
          setTimeout(() => setCopied(false), 1_500);
        });
      }}
    >
      {copied ? <LuCheck aria-hidden /> : <LuCopy aria-hidden />}
    </Action>
  );
}

/** One answer's Markdown; earlier parts keep their rendering while a later one streams. */
const Text = memo(function Text({ text }: { text: string }) {
  return <Markdown>{text}</Markdown>;
});

const NO_SOURCES: AnswerSource[] = [];

/** One text of an answer: its references as numbers once the server checked them, until then left out. */
function AnswerText({
  text,
  sources,
  writing,
}: {
  text: string;
  sources: AnswerSource[];
  writing: boolean;
}) {
  const plain = <Text text={withoutReferences(text, writing)} />;
  if (!SourcedText || sources.length === 0) return plain;
  return (
    <Suspense fallback={plain}>
      <SourcedText text={text} sources={sources} />
    </Suspense>
  );
}

/** The model's reasoning, folded into one muted line ("Thinking..." while it is written). */
function Reasoning({ text, writing }: { text: string; writing: boolean }) {
  return (
    <details className="group/reasoning text-sm text-muted">
      <summary className="activity-line">
        <span className={writing ? "animate-pulse" : undefined}>
          {writing ? "Thinking..." : "Reasoning"}
        </span>
        <LuChevronRight
          aria-hidden
          className="size-4 shrink-0 transition-transform group-open/reasoning:rotate-90"
        />
      </summary>
      <p className="mt-1 mb-2 border-l border-line pl-3 leading-relaxed whitespace-pre-wrap">
        {text}
      </p>
    </details>
  );
}

type Part = ViewMessage["parts"][number];

/** What `FileView` shows of a file part. */
function shown({ fileId, name, mediaType }: Extract<Part, { type: "file" }>) {
  return { fileId, name, image: mediaType.startsWith("image/") };
}

/** An answer's parts in order, with each run of consecutive tool calls as one group. */
export function groupParts(
  parts: Part[]
): ({ index: number; part: Part } | { index: number; calls: ToolCall[] })[] {
  const items: ({ index: number; part: Part } | { index: number; calls: ToolCall[] })[] = [];
  parts.forEach((part, index) => {
    const previous = items.at(-1);
    if (part.type === "toolCall") {
      if (previous && "calls" in previous) previous.calls.push(part);
      else items.push({ index, calls: [part] });
      return;
    }
    // Empty text between calls (a stream's placeholder) does not split their group.
    if (part.type === "text" && !part.text.trim() && previous && "calls" in previous) return;
    items.push({ index, part });
  });
  return items;
}

function Assistant({
  message,
  results,
  writing,
  running,
  names,
}: {
  message: ViewMessage;
  results: Map<string, ToolResult>;
  writing: boolean;
  running: boolean;
  names: ToolNames;
}) {
  const sources = message.details?.sources ?? NO_SOURCES;
  const visible = message.parts.some((part) => part.type !== "text" || part.text);
  const hasText = message.parts.some((part) => part.type === "text" && part.text.trim() !== "");
  return (
    // Screen readers hear an answer once it is written, not every piece of it.
    <div className="answer-parts" aria-live="polite" aria-busy={writing || undefined}>
      {groupParts(message.parts).map((item) => {
        const key = `${message.id}-${item.index}`;
        if ("calls" in item) {
          return (
            <Fragment key={key}>
              <ToolGroup calls={item.calls} results={results} running={running} {...names} />
              <OfferedThreads calls={item.calls} results={results} />
            </Fragment>
          );
        }
        const { part, index } = item;
        const unfinished = writing && index === message.parts.length - 1;
        switch (part.type) {
          case "text":
            return part.text ? (
              <AnswerText key={key} text={part.text} sources={sources} writing={unfinished} />
            ) : null;
          case "reasoning":
            return part.text ? <Reasoning key={key} text={part.text} writing={unfinished} /> : null;
          case "file":
            return <FileView key={key} {...shown(part)} />;
          case "drawing":
            return <Drawing key={key} />;
          case "audio":
            return (
              <div key={key} className="space-y-1">
                <AudioPart fileId={part.fileId} label="Spoken Reply" durationMs={part.durationMs} />
                {/* The transcript is the answer's text; it shows here only when there is none. */}
                {part.transcript && !hasText ? <Text text={part.transcript} /> : null}
              </div>
            );
          default:
            return null;
        }
      })}
      {writing && !visible ? (
        <p className="flex items-center gap-2 text-sm text-muted">
          <span aria-hidden className="size-2.5 animate-pulse rounded-full bg-accent" />
          <span className="animate-pulse">Answering...</span>
        </p>
      ) : null}
    </div>
  );
}

/** A user message's attachments, and its recordings with the provider's transcript under each. */
function UserFiles({ message }: { message: ViewMessage }) {
  const files = message.parts.flatMap((part) =>
    part.type === "file" || part.type === "audio" ? [part] : []
  );
  if (files.length === 0) return null;
  return (
    <div className="flex flex-wrap justify-end gap-2">
      {files.map((part) =>
        part.type === "file" ? (
          <FileView key={part.fileId} {...shown(part)} />
        ) : (
          <div key={part.fileId} className="flex max-w-[85%] flex-col items-end gap-1">
            <AudioPart fileId={part.fileId} label={VOICE_MESSAGE} durationMs={part.durationMs} />
            {part.transcript ? (
              <p className="text-right text-sm text-muted whitespace-pre-wrap">{part.transcript}</p>
            ) : null}
          </div>
        )
      )}
    </div>
  );
}

const REPORT_STATE: Record<ReportOutcome, string> = {
  done: "",
  awaiting_approval: "Waits for Your Approval",
  failed: "Failed",
};

/** What a schedule reported: its name, how the run went, its answer, and the way to the run. */
function Report({
  report,
  text,
}: {
  report: { title: string; chatId: string; outcome: ReportOutcome };
  text: string;
}) {
  const state = REPORT_STATE[report.outcome];
  return (
    <section
      aria-label={`Report: ${report.title}`}
      className="space-y-2 rounded-lg border border-line px-3.5 py-3"
    >
      <p className="flex items-center gap-2 text-sm">
        <LuCalendarClock aria-hidden className="shrink-0 text-accent" />
        <span className="min-w-0 truncate font-semibold">{report.title}</span>
        {state ? (
          <span className={report.outcome === "failed" ? "text-danger" : "text-muted"}>
            {state}
          </span>
        ) : null}
        <Link to={link.chat(report.chatId)} className="text-link ml-auto shrink-0">
          Show Run
        </Link>
      </p>
      {text ? <AnswerText text={text} sources={NO_SOURCES} writing={false} /> : null}
    </section>
  );
}

/** A user message: its files and text, and Edit (send again, replacing everything after it). */
function User({
  message,
  later,
  onEdit,
}: {
  message: ViewMessage;
  /** How many later messages an edit deletes. */
  later: number;
  onEdit?: (text: string) => Promise<boolean>;
}) {
  const text = messageText(message.parts);
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(text);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const warning = editWarning(later);
  const hasFiles = message.parts.some((part) => part.type !== "text");

  async function submit() {
    if (!onEdit) return;
    setConfirming(false);
    setBusy(true);
    const ok = await onEdit(value.trim());
    setBusy(false);
    if (ok) setEditing(false);
  }

  if (editing && onEdit) {
    const empty = value.trim() === "" && !hasFiles;
    return (
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (empty) return;
          if (warning) setConfirming(true);
          else void submit();
        }}
      >
        <UserFiles message={message} />
        <label htmlFor={id} className="sr-only">
          Edit Message
        </label>
        <textarea
          id={id}
          value={value}
          rows={3}
          // biome-ignore lint/a11y/noAutofocus: the field opens because the user asked to edit
          autoFocus
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              setEditing(false);
            }
          }}
          className="field-input mt-0 max-h-72 min-h-20 resize-y"
        />
        {warning ? <p className="field-hint mt-0">{warning}</p> : null}
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={() => setEditing(false)} disabled={busy}>
            Cancel
          </Button>
          <Button type="submit" busy={busy} disabled={empty}>
            Send
          </Button>
        </div>
        <ConfirmDialog
          open={confirming}
          title="Edit and Resend?"
          confirm="Edit and Resend"
          busy={busy}
          onConfirm={() => void submit()}
          onCancel={() => setConfirming(false)}
        >
          <p>{warning}</p>
        </ConfirmDialog>
      </form>
    );
  }

  return (
    <div className="group/user space-y-1">
      <UserFiles message={message} />
      {text ? <Bubble>{text}</Bubble> : null}
      {onEdit || text ? (
        // With a mouse the actions show on hover or focus; touch screens always show them.
        <div className="-mb-1 flex justify-end gap-0.5 pointer-fine:opacity-0 pointer-fine:transition-opacity pointer-fine:group-hover/user:opacity-100 pointer-fine:group-focus-within/user:opacity-100">
          {text ? <CopyAction text={text} /> : null}
          {onEdit ? (
            <Action
              label="Edit"
              onClick={() => {
                setValue(text);
                setEditing(true);
              }}
            >
              <LuPencil aria-hidden />
            </Action>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/** A failed answer: the error, a link to the settings of a rejected key for whoever can change it, and Retry. */
function ErrorBanner({ error, onRetry }: { error: string; onRetry?: () => void }) {
  const manages = useManages();
  const encrypted = useEncrypted();
  const connections = encrypted ? path.connections : manages ? path.providers : undefined;
  return (
    <div role="alert" className="form-alert flex flex-wrap items-center gap-x-3 gap-y-2">
      <span className="min-w-0 flex-1">{error}</span>
      {connections && keyRejected(error) ? (
        <Link to={connections} className="text-link">
          {encrypted ? "AI Connections" : "Provider Settings"}
        </Link>
      ) : null}
      {onRetry ? (
        <Button variant="secondary" onClick={onRetry}>
          <LuRotateCcw aria-hidden />
          Retry
        </Button>
      ) : null}
    </div>
  );
}

/** An answer cut short by a limit, with Continue. */
function LimitNote({ reason, onContinue }: { reason: string; onContinue?: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-3 text-sm text-muted">
      <span>{reason}</span>
      {onContinue ? (
        <Button variant="secondary" onClick={onContinue}>
          Continue
        </Button>
      ) : null}
    </div>
  );
}

/**
 * How an answer ended, under it: stopped, failed (with Retry), declined, waiting for decisions
 * elsewhere, or cut short by a limit (with Continue). Retry and Continue belong to the last answer.
 */
function Ending({
  message,
  actions,
  redoable,
}: {
  message: ViewMessage;
  actions?: ListActions;
  redoable: boolean;
}) {
  switch (message.status) {
    case "cancelled":
      return <p className="text-sm text-muted">Stopped.</p>;
    case "error":
      return (
        <ErrorBanner
          error={message.error ?? "The answer failed."}
          onRetry={redoable ? actions?.retry : undefined}
        />
      );
    case "refused":
      return message.error ? <p className="form-warning">{message.error}</p> : null;
    case "awaiting_approval":
      return actions ? null : <p className="text-sm text-warn">Waiting for a tool decision.</p>;
    default: {
      const reason = continueReason(message);
      if (!reason) return null;
      return (
        <LimitNote
          reason={reason}
          onContinue={actions ? () => actions.continue(CONTINUE_TEXT) : undefined}
        />
      );
    }
  }
}

/** The sources of an answer, under it. */
function SourceRow({ sources }: { sources: AnswerSource[] }) {
  if (!SourceList || sources.length === 0) return null;
  return (
    <Suspense fallback={null}>
      <SourceList sources={sources} />
    </Suspense>
  );
}

/** The files, chats, and memories an answer used, as chips under it. */
function UsedRow({ used }: { used: Used }) {
  if (usedNothing(used)) return null;
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-xs">
      <span className="text-muted">Used</span>
      {used.memories.length > 0 ? (
        <Link to={path.memory} className="chip">
          <LuBrain aria-hidden className="shrink-0 text-muted" />
          {plural(used.memories.length, "Memory", "Memories")}
        </Link>
      ) : null}
      {used.files.map((name) => (
        <span key={name} className="chip hover:bg-canvas">
          <LuFileText aria-hidden className="shrink-0 text-muted" />
          <span className="truncate">{name}</span>
        </span>
      ))}
      {used.chats.map((chat) => (
        <Link key={chat.id} to={link.chat(chat.id)} className="chip">
          <LuMessageSquare aria-hidden className="shrink-0 text-muted" />
          <span className="truncate">{chat.title}</span>
        </Link>
      ))}
    </div>
  );
}

/** The calls of the last answer that wait for a decision. */
function Approvals({
  message,
  calls,
  actions,
  names,
}: {
  message: ViewMessage;
  calls: ToolCall[];
  actions: ListActions;
  names: ToolNames;
}) {
  if (calls.length === 0) return null;
  return (
    <ApprovalPanel
      calls={calls}
      onDecide={(decisions) => actions.decide(message.id, decisions)}
      {...names}
    />
  );
}

/** Copy and Regenerate, on the answer that ends a turn. */
function TurnActions({
  text,
  redo,
  onRegenerate,
}: {
  text: string;
  /** Whether the answer can be asked for again at all; it waits while a turn runs. */
  redo: boolean;
  onRegenerate?: () => void;
}) {
  return (
    <>
      {text ? <CopyAction text={text} /> : null}
      {redo ? (
        <Action label="Regenerate" onClick={() => onRegenerate?.()} disabled={!onRegenerate}>
          <LuRefreshCw aria-hidden />
        </Action>
      ) : null}
    </>
  );
}

/** An answer's `...` menu. */
function MoreActions({
  id,
  text,
  menu,
  main = false,
}: {
  id: string;
  text: string;
  menu: AnswerMenu;
  main?: boolean;
}) {
  const { fork, remember } = menu;
  const items: MenuItem[] = [
    {
      key: "fork",
      label: main ? "Continue in Thread" : "Fork From Here",
      icon: <LuGitFork />,
      onSelect: () => fork(id),
    },
    ...(remember && text
      ? [
          {
            key: "remember",
            label: "Remember This",
            icon: <LuBrain />,
            onSelect: () => remember(text),
          },
        ]
      : []),
  ];
  return (
    <Menu
      label="More Actions"
      items={items}
      align="start"
      side="above"
      trigger={
        <>
          <span className="sr-only">More Actions</span>
          <LuEllipsis aria-hidden />
        </>
      }
      buttonClass="quiet-button"
    />
  );
}

type RowProps = {
  message: ViewMessage;
  /** Every message on screen, for what an edit deletes. */
  messages: ViewMessage[];
  results: Map<string, ToolResult>;
  names: ToolNames;
  /** The message is the last answer: Retry, Continue, and decisions are its. */
  last: boolean;
  /** The message ends its turn (the next message is the user's, or none): Copy and Regenerate are its. */
  final: boolean;
  /** The message is the last finished answer, whose details Ctrl/Cmd+I opens. */
  latest: boolean;
  writing: boolean;
  running: boolean;
  /** Its question can be sent again: any in a thread, only the last one of a main thread. */
  redoable: boolean;
  /** Earlier messages were left out of the model's context. */
  divider: boolean;
  actions?: ListActions;
  menu?: AnswerMenu;
  memoryChatId?: string;
};

/**
 * An answer with its approvals, its ending, and under it a row: (the one that ends a turn) Copy
 * and Regenerate, then once it is written its details button. Regenerating the last answer asks
 * for another one; an earlier one sends its question again, which replaces everything after it.
 */
function Answer({
  message,
  results,
  names,
  writing,
  running,
  latest,
  final,
  redoable,
  question,
  actions,
  own,
  menu,
  memoryChatId,
  used,
}: Omit<RowProps, "messages" | "last" | "divider"> & {
  /** What the whole turn used, on the answer that ends it. */
  used: Used | null;
  /** The user message this answer's turn began with. */
  question?: ViewMessage;
  /** The actions, when this is the last answer and no turn runs. */
  own?: ListActions;
}) {
  const pending = own ? pendingCalls(message) : [];
  const text = messageText(message.parts);
  const sources = message.details?.sources ?? NO_SOURCES;
  const written = message.status !== "streaming" && !writing;
  const ended = final && written && pending.length === 0 && question !== undefined;
  const regenerate = () => {
    if (own) own.regenerate();
    else if (actions && question) void actions.edit(question, messageText(question.parts));
  };
  return (
    <>
      <Assistant
        message={message}
        results={results}
        writing={writing}
        running={running}
        names={names}
      />
      {own ? <Approvals message={message} calls={pending} actions={own} names={names} /> : null}
      <Ending message={message} actions={own} redoable={redoable} />
      <SourceRow sources={sources} />
      {used ? <UsedRow used={used} /> : null}
      {written ? (
        <div className="-ml-1.5 flex min-w-0 items-center gap-0.5">
          {ended ? (
            <TurnActions
              redo={redoable}
              text={withSourceNames(text, sources)}
              onRegenerate={actions ? regenerate : undefined}
            />
          ) : null}
          <AnswerInfo message={message} shortcut={latest} chatId={memoryChatId} />
          {ended && menu ? (
            <MoreActions
              id={message.id}
              text={withoutReferences(text, false)}
              menu={menu}
              main={names.main}
            />
          ) : null}
        </div>
      ) : null}
    </>
  );
}

function Row(props: RowProps) {
  const report = reportOf(props.message);
  if (!report) return <Turn {...props} />;
  return (
    <li id={messageAnchor(props.message.id)} className="scroll-mt-4">
      <Report report={report} text={messageText(props.message.parts)} />
    </li>
  );
}

/** A message of a turn: what the user wrote, or an answer. */
function Turn({ message, messages, last, divider, actions, ...rest }: RowProps) {
  const draft = message.id === DRAFT_ID;
  const at = messages.indexOf(message);
  const question = messages.slice(0, at).reverse().find(isQuestion);
  const used =
    rest.final && !rest.writing && message.role === "assistant"
      ? usedIn(messages.slice(question ? messages.indexOf(question) : 0, at + 1), rest.results)
      : null;
  return (
    <li id={draft ? undefined : messageAnchor(message.id)} className="scroll-mt-4 space-y-2">
      {divider ? (
        <p className="flex items-center gap-3 text-xs text-muted">
          <span aria-hidden className="h-px flex-1 bg-line" />
          Earlier Messages Not Sent
          <span aria-hidden className="h-px flex-1 bg-line" />
        </p>
      ) : null}
      {message.role === "user" ? (
        <User
          message={message}
          later={laterCount(messages, message.id)}
          onEdit={
            actions && !draft && rest.redoable ? (value) => actions.edit(message, value) : undefined
          }
        />
      ) : (
        <Answer
          message={message}
          question={question}
          actions={actions}
          own={last ? actions : undefined}
          used={used}
          {...rest}
        />
      )}
    </li>
  );
}

/**
 * What of `between` shows after the message at `index`: what began before the next message was
 * saved. What began before the first visible message (`hidden` ones come earlier) does not show.
 */
export function began(
  shown: Pick<ViewMessage, "createdAt">[],
  index: number,
  hidden: number,
  between: Between[]
): Between[] {
  const from = shown[index]?.createdAt;
  const first = shown[hidden]?.createdAt;
  if (!from || !first || index < hidden) return [];
  const next = shown[index + 1]?.createdAt;
  return between.filter(({ at }) => at >= from && (next === undefined || at < next));
}

/**
 * The conversation: saved messages, the user's new message, and the answer streaming in. User
 * text shows as typed; answers render as Markdown without raw HTML (model output is untrusted),
 * with reasoning folded into a line, consecutive tool calls folded into one line that opens
 * their cards with the results (tool messages show inside the calls they answer), approval cards, error banners with Retry, and Continue after a limit.
 * Each user message offers Edit, and the answer that ends each turn Copy and Regenerate (Regenerate waits while a turn runs);
 * every written answer has its details button (how it was served). The answer that ends a turn lists
 * what the turn used, and a summarized chat starts with its summary in place of the messages it covers.
 */
export function MessageList({
  messages,
  writing,
  running = false,
  windowStartId = null,
  actions,
  menu,
  summary = null,
  memoryChatId,
  target = "",
  titles,
  servers,
  schedule,
  main = false,
  between = [],
  earlier,
}: MessageListProps) {
  const results = toolResults(messages);
  const last = lastAnswer(messages);
  const latest = [...messages]
    .reverse()
    .find(
      (message) =>
        message.role === "assistant" && message.status !== "streaming" && !writing?.has(message.id)
    );
  const names: ToolNames = { titles, servers, schedule, main };
  const shown = messages.filter((message) => message.role !== "tool");
  // The summary covers whole turns, so its last message may be a tool's, which does not show.
  const through = summary
    ? messages.findIndex((message) => message.id === summary.throughMessageId)
    : -1;
  const covered = messages.slice(0, through + 1).filter((message) => message.role !== "tool");
  const [chosen, setChosen] = useState<boolean | null>(null);
  const originals = chosen ?? covered.some((message) => messageAnchor(message.id) === target);
  const hidden = originals ? 0 : covered.length;
  // What a report follows stays as it is: sending it again would delete the report.
  const newest = shown.reduce((at, message, index) => (message.role === "user" ? index : at), 0);
  return (
    <ol className="space-y-4">
      {summary && covered.length > 0 ? (
        <SummaryCard
          summary={summary}
          count={earlier ? null : covered.length}
          open={originals}
          onToggle={() => setChosen(!originals)}
        />
      ) : null}
      {earlier && hidden === 0 ? (
        <li className="flex justify-center">
          <Button variant="secondary" busy={earlier.busy} onClick={earlier.load}>
            Show Earlier Messages
          </Button>
        </li>
      ) : null}
      {shown.map((message, index) =>
        index < hidden ? null : (
          <Fragment key={message.id}>
            <Row
              message={message}
              messages={messages}
              results={results}
              names={names}
              last={message.id === last?.id}
              final={
                shown.slice(index + 1).find((item) => reportOf(item) === null)?.role !== "assistant"
              }
              latest={message.id === latest?.id}
              writing={writing?.has(message.id) ?? false}
              running={running}
              divider={message.id === windowStartId && index > covered.length}
              actions={actions}
              menu={menu}
              memoryChatId={memoryChatId}
              redoable={!main || index >= newest}
            />
            {began(shown, index, hidden, between).map((item) => (
              <li key={item.key}>{item.node}</li>
            ))}
          </Fragment>
        )
      )}
    </ol>
  );
}
