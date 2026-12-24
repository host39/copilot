import type { ChatSummaryResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { closeChat, deleteChat, reopenChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { offeredThread, type Results } from "@web/components/Chat/thread-tools";
import { ChatDots, chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { usePersonas } from "@web/hooks/usePersonas";
import type { ToolCall } from "@web/routes/chat/stream";
import path, { link } from "@web/routes/path";
import { ago, date } from "@web/routes/settings/format";
import { type ReactNode, useEffect, useState } from "react";
import { LuMessageSquare, LuPlus } from "react-icons/lu";
import { Link, useLocation } from "react-router-dom";

/**
 * The threads of an assistant or agent, without its main one and what tasks began. The main thread
 * of a privileged assistant tells what its schedules found; for the others a run is a thread.
 * `closed` leaves only the closed or only the open ones.
 */
export function useThreads(personaId: string, closed?: boolean, enabled = true) {
  const persona = usePersonas().data?.find((item) => item.id === personaId);
  const scheduled = persona?.privileged ? false : undefined;
  const filter = { personaId, main: false, scheduled, delegated: false, closed };
  return useChatPages(filter, enabled && persona !== undefined);
}

/** Closes a thread, or opens a closed one again. */
export function useOpenState(chatId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (to: "close" | "reopen") => (to === "close" ? closeChat : reopenChat)(chatId),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: keys.chat(chatId), exact: true });
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      void client.invalidateQueries({ queryKey: keys.notes });
    },
  });
}

/** The button that opens a closed thread again, and why it could not. */
function Reopen({ chatId, label }: { chatId: string; label: string }) {
  const open = useOpenState(chatId);
  return (
    <>
      <button
        type="button"
        className="text-link relative"
        disabled={open.isPending}
        onClick={() => open.mutate("reopen")}
      >
        {label}
      </button>
      {open.isError ? (
        <span role="alert" className="text-danger">
          {describeError(open.error).message}
        </span>
      ) : null}
    </>
  );
}

/** Says in a conversation that a thread was closed (`name`, or the one shown), with Undo. */
export function ClosedLine({ chatId, name }: { chatId: string; name?: string }) {
  return (
    <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
      {name ? `"${name}" was closed.` : "This thread is closed. Writing here opens it again."}
      <Reopen chatId={chatId} label="Undo" />
    </p>
  );
}

/** What a closed thread left behind. */
function kept(notes: number): string {
  if (notes === 0) return "";
  return notes === 1 ? "1 note" : `${notes} notes`;
}

/** `CLOSED_DAYS` in copilot-core: then a closed thread is deleted. */
const CLOSED_DAYS = 7;

/** Until when a closed thread can be restored. Nothing once that is over and its notes are late. */
export function restorable(closedAt: string, now = Date.now()): string {
  const until = Date.parse(closedAt) + CLOSED_DAYS * 24 * 60 * 60 * 1000;
  return until > now ? `until ${date(new Date(until).toISOString())}` : "";
}

type CardProps = { chatId: string; name: string; detail?: ReactNode; children?: ReactNode };

/** The way into a thread. `children` stand beside its name. */
function Card({ chatId, name, detail, children }: CardProps) {
  return (
    <div className="relative flex items-center gap-3 rounded-lg border border-line bg-canvas px-3.5 py-3 hover:bg-raised">
      <span
        aria-hidden
        className="flex size-9 shrink-0 items-center justify-center rounded-md bg-accent/10 text-accent"
      >
        <LuMessageSquare />
      </span>
      <div className="min-w-0 flex-1">
        <p className="flex items-center gap-2">
          <Link
            to={link.chat(chatId)}
            // The whole card is the link.
            className="min-w-0 truncate font-semibold after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:rounded-lg focus-visible:after:outline-2 focus-visible:after:outline-accent"
          >
            {name}
          </Link>
          {children}
        </p>
        {detail ? <p className="text-xs text-muted">{detail}</p> : null}
      </div>
      <span aria-hidden className="text-sm font-medium text-accent">
        Open
      </span>
    </div>
  );
}

/**
 * A thread: its name, when it was last used, and the way into it. A closed one says what it left,
 * and can be restored.
 */
export function ThreadCard({ thread }: { thread: ChatSummaryResponse }) {
  if (thread.closedAt) {
    const detail = ["Closed", ago(thread.closedAt), kept(thread.notes)].filter(Boolean).join(" · ");
    return (
      <Card
        chatId={thread.id}
        name={chatTitle(thread)}
        detail={
          <span className="flex flex-wrap items-center gap-x-2">
            {detail}
            <Reopen chatId={thread.id} label="Restore" />
            {restorable(thread.closedAt)}
          </span>
        }
      />
    );
  }
  const detail = [thread.pinned ? "Pinned" : "", ago(thread.updatedAt)].filter(Boolean).join(" · ");
  return (
    <Card chatId={thread.id} name={chatTitle(thread)} detail={detail}>
      <ChatDots chat={thread} />
    </Card>
  );
}

/** The card of a thread that the assistant started, with Undo until it is used. */
export function StartedCard({ thread }: { thread: ChatSummaryResponse }) {
  const client = useQueryClient();
  const undo = useMutation({
    mutationFn: () => deleteChat(thread.id),
    onSettled: () => client.invalidateQueries({ queryKey: [...keys.chats, "list"] }),
  });
  return (
    <div className="space-y-1">
      <ThreadCard thread={thread} />
      <p className="flex items-center gap-2 text-xs text-muted">
        The assistant started this thread. The messages stay here too.
        <button
          type="button"
          className="text-link"
          disabled={undo.isPending}
          onClick={() => undo.mutate()}
        >
          Undo
        </button>
      </p>
      <FormAlert>{undo.isError ? describeError(undo.error).message : null}</FormAlert>
    </div>
  );
}

/** The cards that `show_thread` calls ask for, one for each thread. */
export function OfferedThreads({ calls, results }: { calls: ToolCall[]; results: Results }) {
  const offered = new Map(
    calls.flatMap((call) => {
      const thread = offeredThread(call, results.get(call.callId));
      return thread ? [[thread.id, thread.name] as const] : [];
    })
  );
  return [...offered].map(([id, name]) => <Card key={id} chatId={id} name={name} />);
}

function More({ pages }: { pages: ReturnType<typeof useThreads> }) {
  return (
    <button
      type="button"
      className="text-link text-sm"
      disabled={pages.isFetchingNextPage}
      onClick={() => void pages.fetchNextPage()}
    >
      Show More
    </button>
  );
}

/** The Threads button of a conversation, and the list it opens (a sheet on phones). */
export function ThreadsButton({ personaId, name }: { personaId: string; name: string }) {
  const [open, setOpen] = useState(false);
  const location = useLocation();
  // Following a link closes the list.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs on every navigation
  useEffect(() => setOpen(false), [location.key]);
  const pages = useThreads(personaId, false);
  const closed = useThreads(personaId, true, open);
  const pinned = pages.chats.filter((thread) => thread.pinned);
  const others = pages.chats.filter((thread) => !thread.pinned);
  const count = pages.hasNextPage ? `${pages.chats.length}+` : String(pages.chats.length);
  return (
    <>
      <button
        type="button"
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
        className="button-quiet shrink-0"
      >
        <LuMessageSquare aria-hidden />
        <span className="max-sm:sr-only">Threads</span>
        {pages.chats.length > 0 ? <span className="tabular-nums">{count}</span> : null}
      </button>
      <Modal open={open} title="Threads" placement="side" onClose={() => setOpen(false)}>
        <div className="space-y-3">
          <Link to={link.newThread(personaId)} className="button-link">
            <LuPlus aria-hidden />
            New Thread
          </Link>
          <FormAlert>{pages.isError ? describeError(pages.error).message : null}</FormAlert>
          {pages.isSuccess && pages.chats.length === 0 ? (
            <p className="text-sm text-muted">
              No open threads. Start one for a subject you want to keep apart.
            </p>
          ) : null}
          <ul className="space-y-2">
            {[...pinned, ...others].map((thread) => (
              <li key={thread.id}>
                <ThreadCard thread={thread} />
              </li>
            ))}
          </ul>
          {pages.hasNextPage ? <More pages={pages} /> : null}
          {closed.chats.length > 0 ? (
            <section className="space-y-2">
              <h3 className="text-sm font-semibold text-muted">Closed</h3>
              <ul className="space-y-2">
                {closed.chats.map((thread) => (
                  <li key={thread.id}>
                    <ThreadCard thread={thread} />
                  </li>
                ))}
              </ul>
              {closed.hasNextPage ? <More pages={closed} /> : null}
            </section>
          ) : null}
          <Link to={path.notes} className="button-quiet">
            {`Show What ${name} Remembers`}
          </Link>
        </div>
      </Modal>
    </>
  );
}
