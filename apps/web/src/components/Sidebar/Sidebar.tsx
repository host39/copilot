import type { ChatSummaryResponse, PersonaResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchChats } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { isAdmin, useUser } from "@web/auth/session";
import { ChatDots } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { ShellContext } from "@web/components/Layout/Shell";
import { Menu } from "@web/components/Menu/Menu";
import { assistantsOf, sharedAgents } from "@web/components/Persona/roles";
import { ariaKeys, KeyHint } from "@web/components/Shortcuts/Keys";
import { countBadge, marks } from "@web/components/Sidebar/groups";
import { useConfirmSignOut } from "@web/hooks/useConfirmSignOut";
import { useCurrentPersona } from "@web/hooks/useCurrentPersona";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePersonas } from "@web/hooks/usePersonas";
import path, { link } from "@web/routes/path";
import { withHint } from "@web/shortcuts";
import { readItem, writeItem } from "@web/storage";
import { type ReactNode, useContext, useId, useState } from "react";
import {
  LuBot,
  LuChevronDown,
  LuClock,
  LuKeyboard,
  LuLogOut,
  LuPanelLeftClose,
  LuPlus,
  LuSearch,
  LuSettings,
  LuSparkles,
} from "react-icons/lu";
import { Link, NavLink, useNavigate } from "react-router-dom";

/** Schedule runs and delegated chats read for the counts of their entries. */
const COUNTED = 100;

function Item({
  to,
  icon,
  badge,
  note,
  children,
}: {
  to: string;
  icon: ReactNode;
  badge?: string | null;
  /** What the badge counts, for screen readers ("unread"). */
  note?: string;
  children: ReactNode;
}) {
  return (
    <NavLink to={to} end className="nav-item">
      <span aria-hidden>{icon}</span>
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {badge ? (
        <span className="count-badge">
          {badge}
          <span className="sr-only">{` ${note}`}</span>
        </span>
      ) : null}
    </NavLink>
  );
}

/** Where a section remembers that the user folded it. */
function foldKey(title: string): string {
  return `copilot.sidebar.folded.${title.toLowerCase()}`;
}

/** A list with a small muted heading that folds it (remembered in this browser). */
function Section({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  const [open, setOpen] = useState(() => readItem(foldKey(title)) !== "1");
  return (
    <section aria-labelledby={id} className="mt-3">
      {/* The action sits in the rows' action column (`right-1`), above the rows' own buttons. */}
      <div className="relative flex min-h-8 items-center pr-10 pl-2.5">
        <h2 id={id}>
          <button
            type="button"
            aria-expanded={open}
            onClick={() => {
              writeItem(foldKey(title), open ? "1" : "0");
              setOpen(!open);
            }}
            className="group/fold flex min-h-8 items-center gap-1 rounded-md text-xs font-semibold text-muted hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:min-h-10"
          >
            <LuChevronDown
              aria-hidden
              className={`size-3 transition-transform ${open ? "" : "-rotate-90"}`}
            />
            {title}
          </button>
        </h2>
        {action ? <div className="absolute top-1/2 right-1 -translate-y-1/2">{action}</div> : null}
      </div>
      {open ? <div className="mt-0.5">{children}</div> : null}
    </section>
  );
}

/**
 * An assistant or an agent, marked while a thread of it is unread or waits, with a `+` for a new
 * thread.
 */
function PersonaRow({
  persona,
  icon,
  current,
  threads,
}: {
  persona: PersonaResponse;
  icon: ReactNode;
  /** The page is about it. */
  current: boolean;
  threads: ChatSummaryResponse[];
}) {
  const start = `New Thread with ${persona.name}`;
  return (
    <li className="group/row relative">
      <Link
        to={link.persona(persona.id)}
        aria-current={current ? "page" : undefined}
        className="nav-item pr-10"
      >
        <span aria-hidden className="flex w-4 justify-center text-muted">
          {persona.icon || icon}
        </span>
        <span className="min-w-0 flex-1 truncate">{persona.name}</span>
        <ChatDots chat={marks(threads, persona.id)} />
      </Link>
      <Link
        to={link.newThread(persona.id)}
        aria-label={start}
        title={start}
        // With a mouse it shows on hover or focus; touch screens always show it.
        className="row-action absolute top-1/2 right-1 -translate-y-1/2 pointer-fine:opacity-0 pointer-fine:group-hover/row:opacity-100 pointer-fine:focus-visible:opacity-100"
      >
        <LuPlus aria-hidden />
      </Link>
    </li>
  );
}

/** The `+` of a section's heading. */
function AddLink({ to, label }: { to: string; label: string }) {
  return (
    <Link to={to} aria-label={label} title={label} className="row-action">
      <LuPlus aria-hidden />
    </Link>
  );
}

/** The assistants, and the agents that belong to no assistant of their own. */
function Personas({ specialists, pathname }: { specialists: boolean; pathname: string }) {
  const current = useCurrentPersona(pathname);
  const { chats: threads } = useChatPages({ scheduled: false, delegated: false });
  const personas = usePersonas();
  const all = personas.data ?? [];
  const agents = sharedAgents(all);
  return (
    <>
      <Section title="Assistants" action={<AddLink to={path.assistantNew} label="New Assistant" />}>
        <ul>
          {assistantsOf(all).map((persona) => (
            <PersonaRow
              key={persona.id}
              persona={persona}
              icon={<LuBot />}
              current={persona.id === current}
              threads={threads}
            />
          ))}
        </ul>
        {personas.isError ? (
          <p role="alert" className="px-3 py-2 text-sm text-danger">
            {describeError(personas.error).message}
          </p>
        ) : null}
      </Section>
      {specialists ? (
        <Section title="Agents" action={<AddLink to={path.agentNew} label="New Agent" />}>
          <ul>
            {agents.map((persona) => (
              <PersonaRow
                key={persona.id}
                persona={persona}
                icon={<LuSparkles />}
                current={persona.id === current}
                threads={threads}
              />
            ))}
          </ul>
          {personas.isSuccess && agents.length === 0 ? (
            <p className="px-2.5 py-1 text-sm text-muted">No agents yet.</p>
          ) : null}
        </Section>
      ) : null}
    </>
  );
}

/** Folds the sidebar away on wide windows; phones close the drawer with its own button. */
function CloseButton() {
  const shell = useContext(ShellContext);
  if (!shell) return null;
  return (
    <button
      type="button"
      onClick={shell.toggleSidebar}
      aria-label="Close Sidebar"
      title={withHint("Close Sidebar", "sidebar")}
      aria-controls="sidebar"
      aria-expanded
      className="icon-button hidden lg:flex"
    >
      <LuPanelLeftClose aria-hidden className="size-[1.125rem]" />
    </button>
  );
}

/** Up to two initials of a name ("Ada Lovelace" is "AL"), for the account row's avatar. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const letters = words.length > 1 ? [words[0], words.at(-1)] : [words[0] ?? "?"];
  return letters
    .map((word) => Array.from(word ?? "")[0] ?? "")
    .join("")
    .toUpperCase();
}

/**
 * The account row at the bottom: avatar and name, and a `...` menu with Settings, Keyboard
 * Shortcuts, and Sign Out.
 */
function Account() {
  const user = useUser();
  const { signOut, dialog } = useConfirmSignOut();
  const navigate = useNavigate();
  const shell = useContext(ShellContext);
  return (
    <div className="flex min-h-12 items-center gap-2.5 pl-1.5">
      <span
        aria-hidden
        className="flex size-[1.875rem] shrink-0 items-center justify-center rounded-full bg-accent text-xs font-semibold text-on-accent"
      >
        {initials(user.displayName)}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium">{user.displayName}</span>
        <span className="block truncate text-xs text-muted">
          {isAdmin(user) ? "Administrator" : `@${user.username}`}
        </span>
      </span>
      <Menu
        label="Account"
        side="above"
        items={[
          {
            key: "settings",
            label: "Settings",
            icon: <LuSettings />,
            hint: "settings",
            onSelect: () => navigate(path.settings),
          },
          {
            key: "shortcuts",
            label: "Keyboard Shortcuts",
            icon: <LuKeyboard />,
            hint: "help",
            onSelect: () => shell?.openShortcuts(),
          },
          {
            key: "sign-out",
            label: "Sign Out",
            icon: <LuLogOut />,
            tone: "danger",
            onSelect: signOut,
          },
        ]}
      />
      {dialog}
    </div>
  );
}

/**
 * The sidebar: Search, Scheduled with its unread count, and Activity with what waits for the user;
 * then folding lists of assistants and agents (schedule runs stay under Scheduled, delegated tasks
 * under Activity); and the account row at the bottom. `pathname` is the page beside it.
 */
export function Sidebar({ pathname }: { pathname: string }) {
  const { specialists } = useFeatures();
  const runs = useQuery({
    queryKey: keys.runs,
    queryFn: ({ signal }) => fetchChats({ scheduled: true, limit: COUNTED }, signal),
  });
  const activity = useQuery({
    queryKey: keys.activity,
    queryFn: ({ signal }) => fetchChats({ delegated: true, limit: COUNTED }, signal),
    enabled: specialists,
  });

  return (
    <nav aria-label="Main" className="flex h-full flex-col bg-surface">
      <div className="flex min-h-15 items-center gap-2.5 pr-3 pl-5">
        <img src="/icons/icon.svg" alt="" className="size-7 rounded-md" />
        <span className="flex-1 font-display text-xl font-semibold">Copilot</span>
        <CloseButton />
      </div>
      <div className="space-y-0.5 px-3 pb-1">
        <Link
          to={path.search}
          aria-keyshortcuts={ariaKeys("search")}
          className="button-quiet my-1.5 w-full justify-start text-muted pointer-coarse:min-h-11"
        >
          <LuSearch aria-hidden />
          <span className="flex-1">Search</span>
          <KeyHint id="search" />
        </Link>
        <Item
          to={path.scheduled}
          icon={<LuClock />}
          badge={countBadge(runs.data?.items ?? [], (chat) => chat.unread)}
          note="unread"
        >
          Scheduled
        </Item>
        {specialists ? (
          <Item
            to={path.activity}
            icon={<LuSparkles />}
            badge={countBadge(activity.data?.items ?? [], (chat) => chat.awaitingApproval)}
            note="waiting for you"
          >
            Activity
          </Item>
        ) : null}
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-3 pb-3">
        <Personas specialists={specialists} pathname={pathname} />
      </div>
      <div className="mx-3 border-t border-line py-1.5">
        <Account />
      </div>
    </nav>
  );
}
