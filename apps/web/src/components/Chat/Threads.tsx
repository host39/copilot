import type { ChatSummaryResponse } from "@copilot/contracts";
import { describeError } from "@web/api/errors";
import { ChatDots, chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { usePersonas } from "@web/hooks/usePersonas";
import path, { link } from "@web/routes/path";
import { ago } from "@web/routes/settings/format";
import { useEffect, useState } from "react";
import { LuMessageSquare, LuPlus } from "react-icons/lu";
import { Link, useLocation } from "react-router-dom";

/**
 * The threads of an assistant or agent, without its main one and what tasks began. The main thread
 * of a privileged assistant tells what its schedules found; for the others a run is a thread.
 */
export function useThreads(personaId: string, enabled = true) {
  const persona = usePersonas().data?.find((item) => item.id === personaId);
  const scheduled = persona?.privileged ? false : undefined;
  const filter = { personaId, main: false, scheduled, delegated: false };
  return useChatPages(filter, enabled && persona !== undefined);
}

/** A thread: its name, when it was last used, and the way into it. */
export function ThreadCard({ thread }: { thread: ChatSummaryResponse }) {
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
            to={link.chat(thread.id)}
            // The whole card is the link.
            className="min-w-0 truncate font-semibold after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:rounded-lg focus-visible:after:outline-2 focus-visible:after:outline-accent"
          >
            {chatTitle(thread)}
          </Link>
          <ChatDots chat={thread} />
        </p>
        <p className="text-xs text-muted">
          {[thread.pinned ? "Pinned" : "", ago(thread.updatedAt)].filter(Boolean).join(" · ")}
        </p>
      </div>
      <span aria-hidden className="text-sm font-medium text-accent">
        Open
      </span>
    </div>
  );
}

/** The Threads button of a conversation, and the list it opens (a sheet on phones). */
export function ThreadsButton({ personaId, name }: { personaId: string; name: string }) {
  const [open, setOpen] = useState(false);
  const location = useLocation();
  // Following a link closes the list.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs on every navigation
  useEffect(() => setOpen(false), [location.key]);
  const pages = useThreads(personaId);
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
              No threads yet. Start one for a subject you want to keep apart.
            </p>
          ) : null}
          <ul className="space-y-2">
            {[...pinned, ...others].map((thread) => (
              <li key={thread.id}>
                <ThreadCard thread={thread} />
              </li>
            ))}
          </ul>
          {pages.hasNextPage ? (
            <button
              type="button"
              className="text-link text-sm"
              disabled={pages.isFetchingNextPage}
              onClick={() => void pages.fetchNextPage()}
            >
              Show More
            </button>
          ) : null}
          <Link to={path.notes} className="button-quiet">
            {`Show What ${name} Remembers`}
          </Link>
        </div>
      </Modal>
    </>
  );
}
