import type { ChatSummaryResponse, SearchHitResponse } from "@copilot/contracts";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { search } from "@web/api/routes/search";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { DialogClose, useModal } from "@web/components/Dialog/Modal";
import { RouteCloseContext } from "@web/components/Dialog/RouteDialog";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { ShellContext } from "@web/components/Layout/Shell";
import { KeyHint } from "@web/components/Shortcuts/Keys";
import path, { link } from "@web/routes/path";
import {
  highlight,
  hitLink,
  queryProblem,
  SEARCH_MAX_CHARS,
  terms,
} from "@web/routes/search/highlight";
import type { ShortcutId } from "@web/shortcuts";
import {
  type KeyboardEvent,
  type ReactNode,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import type { IconType } from "react-icons";
import {
  LuBot,
  LuCalendarClock,
  LuKeyboard,
  LuLoaderCircle,
  LuMessageSquare,
  LuSearch,
  LuSettings,
  LuSquarePen,
} from "react-icons/lu";
import { useNavigate, useSearchParams } from "react-router-dom";

/** The query parameter that holds the search text, so a search can be shared and reloaded. */
const QUERY_PARAM = "q";
/** Results per search (the server's cap). */
const RESULTS = 50;
/** Typing pauses this long before the search runs. */
const DEBOUNCE_MS = 300;
/** Recent chats shown before anything is typed. */
const RECENT = 6;

/** `text` with the parts that match `words` marked. */
function Marked({ text, words }: { text: string; words: string[] }) {
  return (
    <>
      {highlight(text, words).map((part, index) =>
        part.match ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: parts never move
          <mark key={index} className="rounded-sm bg-accent/20 text-fg">
            {part.text}
          </mark>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: parts never move
          <span key={index}>{part.text}</span>
        )
      )}
    </>
  );
}

/** A palette action: where it goes (or what it does) and its shortcut. */
export type Action = {
  id: string;
  label: string;
  icon: IconType;
  to?: string;
  /** Instead of a place: the cheat sheet, or a thread with who the page is about. */
  run?: "shortcuts" | "thread";
  hint?: ShortcutId;
};

export const ACTIONS: readonly Action[] = [
  { id: "new-thread", label: "New Thread", icon: LuSquarePen, run: "thread", hint: "newThread" },
  { id: "new-assistant", label: "New Assistant", icon: LuBot, to: path.assistantNew },
  { id: "scheduled", label: "Scheduled", icon: LuCalendarClock, to: path.scheduled },
  { id: "settings", label: "Settings", icon: LuSettings, to: path.settings, hint: "settings" },
  {
    id: "shortcuts",
    label: "Keyboard Shortcuts",
    icon: LuKeyboard,
    run: "shortcuts",
    hint: "help",
  },
];

/** The actions whose label holds every word of `query` (all of them for an empty query). */
export function matchActions(query: string, actions: readonly Action[] = ACTIONS): Action[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return actions.filter((action) =>
    words.every((word) => action.label.toLowerCase().includes(word))
  );
}

/** The option a key moves to among `count` options: Up and Down wrap, Home and End jump. */
export function moveActive(key: string, active: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return (active + 1) % count;
    case "ArrowUp":
      return (active - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

type Option = {
  key: string;
  group: string;
  icon: ReactNode;
  label: ReactNode;
  detail?: ReactNode;
  hint?: ShortcutId;
  open: () => void;
};

/**
 * Search, as a command palette over the page: the field at the top, then the threads whose title
 * or messages match (the matching words marked), the actions whose name matches, and before
 * anything is typed the recent threads. Up and Down move through the list, Enter opens the
 * highlighted entry, and Escape closes the palette. The text stays in the address (`?q=`), so a
 * search can be shared and reloaded.
 */
export default function SearchPage() {
  const [params, setParams] = useSearchParams();
  const query = params.get(QUERY_PARAM) ?? "";
  const [text, setText] = useState(query);
  const [active, setActive] = useState(0);
  const navigate = useNavigate();
  const close = useContext(RouteCloseContext);
  const shell = useContext(ShellContext);
  const modal = useModal();
  const listId = useId();
  const list = useRef<HTMLDivElement>(null);
  const problem = queryProblem(query);
  const results = useQuery({
    queryKey: keys.search(query.trim()),
    queryFn: ({ signal }) => search(query.trim(), RESULTS, signal),
    enabled: problem === null,
    placeholderData: keepPreviousData,
  });
  const recent = useChatPages({ scheduled: false, closed: false });

  // Typing updates the address after a pause, which runs the search.
  useEffect(() => {
    if (text === query) return;
    const timer = setTimeout(() => {
      setParams(text.trim() ? { [QUERY_PARAM]: text } : {}, { replace: true });
    }, DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [text, query, setParams]);

  const typed = text.trim();
  const words = terms(query);
  const go = (to: string) => navigate(to, { replace: true });
  const options = paletteOptions({
    typed,
    words,
    recent: recent.chats,
    hits: problem === null && typed !== "" ? results.data : undefined,
    go,
    run: {
      shortcuts: () => {
        close();
        shell?.openShortcuts();
      },
      thread: () => {
        if (shell?.personaId) go(link.newThread(shell.personaId));
      },
    },
  });
  const current = Math.min(active, Math.max(options.length - 1, 0));
  const optionId = (index: number) => `${listId}-${index}`;

  // biome-ignore lint/correctness/useExhaustiveDependencies: the highlight follows the text
  useEffect(() => setActive(0), [typed, results.data]);

  useEffect(() => {
    list.current
      ?.querySelector(`[id="${optionId(current)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  });

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter") {
      event.preventDefault();
      options[current]?.open();
      return;
    }
    // Home and End stay the field's own keys.
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const next = moveActive(event.key, current, options.length);
    if (next === null) return;
    event.preventDefault();
    setActive(next);
  }

  const searching = problem === null && typed !== "" && results.isFetching;
  const tooLong = typed !== "" && query.trim() !== "" && problem !== null;
  const failed = problem === null && typed !== "" && results.isError;
  const empty =
    problem === null && typed !== "" && results.isSuccess && (results.data ?? []).length === 0;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageTitle page="Search" />
      <h1 id={modal?.titleId} className="sr-only">
        Search
      </h1>
      <search className="flex shrink-0 items-center gap-2 border-b border-line pr-2 pl-4">
        {searching ? (
          <LuLoaderCircle
            aria-hidden
            className="size-[1.125rem] shrink-0 animate-spin text-muted"
          />
        ) : (
          <LuSearch aria-hidden className="size-[1.125rem] shrink-0 text-muted" />
        )}
        <label htmlFor="search" className="sr-only">
          Search Threads
        </label>
        <input
          id="search"
          type="search"
          role="combobox"
          aria-expanded={options.length > 0}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={options.length > 0 ? optionId(current) : undefined}
          value={text}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={keyDown}
          placeholder="Search threads or type a command"
          maxLength={SEARCH_MAX_CHARS * 2}
          autoComplete="off"
          spellCheck={false}
          // biome-ignore lint/a11y/noAutofocus: the palette exists to type a search
          autoFocus
          data-autofocus
          className="min-h-13 min-w-0 flex-1 bg-transparent text-base text-fg placeholder:text-muted focus:outline-none sm:text-[0.9375rem] [&::-webkit-search-cancel-button]:hidden"
        />
        <kbd aria-hidden className="kbd hidden pointer-fine:inline-flex">
          Esc
        </kbd>
        <DialogClose className="pointer-fine:hidden" />
      </search>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1.5" aria-live="polite">
        {tooLong ? <p className="px-3 py-2 text-sm text-danger">{problem}</p> : null}
        {failed ? (
          <p className="px-3 py-2 text-sm text-danger">{describeError(results.error).message}</p>
        ) : null}
        {empty ? (
          <p className="px-3 py-2 text-sm text-muted">{`No threads match “${typed}”.`}</p>
        ) : null}
        <div ref={list} id={listId} role="listbox" aria-label="Results">
          {groups(options).map((group, at) => (
            // biome-ignore lint/a11y/useSemanticElements: a listbox groups its options with the group role; a fieldset groups form controls
            <div key={group.name} role="group" aria-labelledby={`${listId}-group-${at}`}>
              <div
                id={`${listId}-group-${at}`}
                role="presentation"
                className="px-3 pt-2.5 pb-1 text-xs font-medium text-muted"
              >
                {group.name}
              </div>
              {group.items.map(({ option, index }) => (
                // biome-ignore lint/a11y/useKeyWithClickEvents: the field's Up, Down, and Enter choose options
                <div
                  key={option.key}
                  id={optionId(index)}
                  role="option"
                  aria-selected={index === current}
                  tabIndex={-1}
                  onClick={option.open}
                  onPointerMove={() => {
                    if (index !== current) setActive(index);
                  }}
                  className="flex min-h-9 cursor-pointer items-start gap-3 rounded-md px-3 py-2 text-sm aria-selected:bg-raised pointer-coarse:min-h-11"
                >
                  <span className="mt-0.5 shrink-0 text-muted">{option.icon}</span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate">{option.label}</span>
                    {option.detail ? (
                      <span className="mt-0.5 line-clamp-2 block break-words text-muted">
                        {option.detail}
                      </span>
                    ) : null}
                  </span>
                  {option.hint ? <KeyHint id={option.hint} /> : null}
                </div>
              ))}
            </div>
          ))}
        </div>
      </div>
      <p
        aria-hidden
        className="hidden shrink-0 items-center gap-3 border-t border-line px-4 py-2 text-xs text-muted pointer-fine:flex"
      >
        <span>
          <kbd className="kbd">↑</kbd> <kbd className="kbd">↓</kbd> to move
        </span>
        <span>
          <kbd className="kbd">Enter</kbd> to open
        </span>
        <span>
          <kbd className="kbd">Esc</kbd> to close
        </span>
      </p>
    </div>
  );
}

/**
 * The palette's entries in order: the recent chats before anything is typed, the matching chats
 * after, then the matching actions.
 */
function paletteOptions(input: {
  typed: string;
  words: string[];
  recent: ChatSummaryResponse[];
  hits: SearchHitResponse[] | undefined;
  go: (to: string) => void;
  run: Record<NonNullable<Action["run"]>, () => void>;
}): Option[] {
  const { typed, go } = input;
  const recent: Option[] =
    typed === ""
      ? input.recent.slice(0, RECENT).map((chat) => ({
          key: `recent-${chat.id}`,
          group: "Recent Threads",
          icon: <LuMessageSquare aria-hidden />,
          label: chatTitle(chat),
          open: () => go(link.chat(chat.id)),
        }))
      : [];
  const hits = (input.hits ?? []).map((hit) => hitOption(hit, input.words, go));
  const actions = matchActions(typed).map((action) => {
    const Icon = action.icon;
    return {
      key: `action-${action.id}`,
      group: "Actions",
      icon: <Icon aria-hidden />,
      label: action.label,
      hint: action.hint,
      open: () => {
        if (action.to) go(action.to);
        else if (action.run) input.run[action.run]();
      },
    };
  });
  return [...recent, ...hits, ...actions];
}

/** `options` in runs of one group, each option with its place in the whole list. */
function groups(options: Option[]): { name: string; items: { option: Option; index: number }[] }[] {
  const runs: { name: string; items: { option: Option; index: number }[] }[] = [];
  options.forEach((option, index) => {
    const last = runs.at(-1);
    if (last?.name === option.group) last.items.push({ option, index });
    else runs.push({ name: option.group, items: [{ option, index }] });
  });
  return runs;
}

/** A search result: the chat, and the matching words of its title or message. */
function hitOption(hit: SearchHitResponse, words: string[], go: (to: string) => void): Option {
  const title = hit.chatTitle.trim() || "New Thread";
  return {
    key: `${hit.chatId}-${hit.messageId ?? "title"}`,
    group: "Threads",
    icon: <LuMessageSquare aria-hidden />,
    label: hit.messageId === null ? <Marked text={title} words={words} /> : title,
    detail:
      hit.messageId === null ? "Matched the title" : <Marked text={hit.snippet} words={words} />,
    open: () => go(hitLink(hit)),
  };
}
