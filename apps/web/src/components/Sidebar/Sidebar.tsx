import type { ProjectResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchChats } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { fetchProjects } from "@web/api/routes/projects";
import { useSignOut, useUser } from "@web/auth/session";
import { ChatRow } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { ShellContext } from "@web/components/Layout/Shell";
import { Menu } from "@web/components/Menu/Menu";
import { ariaKeys, KeyHint } from "@web/components/Shortcuts/Keys";
import { groupByDay, unreadBadge } from "@web/components/Sidebar/groups";
import { RowMenu } from "@web/components/Sidebar/RowMenu";
import { newChatLink } from "@web/routes/home/draft";
import path, { link } from "@web/routes/path";
import { type ShortcutId, withHint } from "@web/shortcuts";
import { readItem, writeItem } from "@web/storage";
import { type ReactNode, useContext, useId, useState } from "react";
import {
  LuCalendarClock,
  LuChevronDown,
  LuFolder,
  LuFolders,
  LuKeyboard,
  LuLogOut,
  LuPanelLeftClose,
  LuPlus,
  LuSearch,
  LuSettings,
  LuSquarePen,
} from "react-icons/lu";
import { Link, NavLink, useNavigate } from "react-router-dom";

/** The sidebar shows the 5 most recently updated projects after the pinned ones. */
const RECENT_PROJECTS = 5;
/** Schedule runs read for the Scheduled entry's unread count. */
const RUNS_READ = 100;

function Item({
  to,
  icon,
  badge,
  hint,
  children,
}: {
  to: string;
  icon: ReactNode;
  badge?: string | null;
  /** The shortcut that opens it, shown at the right with a mouse or trackpad. */
  hint?: ShortcutId;
  children: ReactNode;
}) {
  return (
    <NavLink
      to={to}
      end
      className="group/item nav-item"
      aria-keyshortcuts={hint ? ariaKeys(hint) : undefined}
    >
      <span className="text-muted" aria-hidden>
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {hint ? (
        <span className="opacity-0 transition-opacity group-hover/item:opacity-100 group-focus-visible/item:opacity-100">
          <KeyHint id={hint} />
        </span>
      ) : null}
      {badge ? (
        <span className="count-badge">
          {badge}
          <span className="sr-only"> unread</span>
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
            className="group/fold flex min-h-8 items-center gap-1 rounded-md text-xs font-medium text-muted hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:min-h-10"
          >
            {title}
            <LuChevronDown
              aria-hidden
              className={`size-3.5 transition-transform ${open ? "" : "-rotate-90"}`}
            />
          </button>
        </h2>
        {action ? <div className="absolute top-1/2 right-1 -translate-y-1/2">{action}</div> : null}
      </div>
      {open ? <div className="mt-0.5">{children}</div> : null}
    </section>
  );
}

/** A chat in the sidebar: its row, and the `...` menu over its right end. */
function ChatItem({ chat }: { chat: Parameters<typeof RowMenu>[0]["chat"] }) {
  return (
    <li className="group/row relative">
      <ChatRow chat={chat} />
      <RowMenu chat={chat} />
    </li>
  );
}

function ProjectRow({ project }: { project: ProjectResponse }) {
  return (
    <li className="group/row relative">
      <NavLink to={link.project(project.id)} className="nav-item pr-10">
        <span aria-hidden className="flex w-4 justify-center text-muted">
          {project.icon || <LuFolder />}
        </span>
        <span className="truncate">{project.name}</span>
      </NavLink>
      <Link
        to={newChatLink(project.id)}
        aria-label={`New chat in ${project.name}`}
        title={`New chat in ${project.name}`}
        // With a mouse it shows on hover or focus; touch screens always show it.
        className="row-action absolute top-1/2 right-1 -translate-y-1/2 pointer-fine:opacity-0 pointer-fine:group-hover/row:opacity-100 pointer-fine:focus-visible:opacity-100"
      >
        <LuPlus aria-hidden />
      </Link>
    </li>
  );
}

function Projects() {
  const pinned = useQuery({
    queryKey: keys.projectList({ pinned: true }),
    queryFn: ({ signal }) => fetchProjects({ pinned: true }, signal),
  });
  const recent = useQuery({
    queryKey: keys.projectList({ pinned: false, limit: RECENT_PROJECTS }),
    queryFn: ({ signal }) => fetchProjects({ pinned: false, limit: RECENT_PROJECTS }, signal),
  });
  const list = [...(pinned.data ?? []), ...(recent.data ?? [])];

  return (
    <Section
      title="Projects"
      action={
        <Link
          to={path.projectNew}
          aria-label="New project"
          title="New project"
          className="row-action"
        >
          <LuPlus aria-hidden />
        </Link>
      }
    >
      {list.length > 0 ? (
        <ul>
          {list.map((project) => (
            <ProjectRow key={project.id} project={project} />
          ))}
        </ul>
      ) : null}
      {list.length === 0 ? (
        <p className="px-2.5 py-1 text-sm text-muted">No projects yet.</p>
      ) : null}
    </Section>
  );
}

function Pinned() {
  const pages = useChatPages({ pinned: true });
  if (pages.chats.length === 0) return null;
  return (
    <Section title="Pinned">
      <ul>
        {pages.chats.map((chat) => (
          <ChatItem key={chat.id} chat={chat} />
        ))}
      </ul>
    </Section>
  );
}

function Recent() {
  const pages = useChatPages({ scheduled: false, pinned: false });
  const groups = groupByDay(pages.chats, new Date());

  return (
    <Section title="Recents">
      {pages.isError ? (
        <p role="alert" className="px-3 py-2 text-sm text-danger">
          {describeError(pages.error).message}
        </p>
      ) : null}
      {pages.isSuccess && groups.length === 0 ? (
        <p className="px-3 py-2 text-sm text-muted">No chats yet.</p>
      ) : null}
      {groups.map((group) => (
        <div key={group.day} className="mb-1">
          <h3 className="px-2.5 pt-2 pb-0.5 text-[0.6875rem] text-muted/80">{group.label}</h3>
          <ul>
            {group.chats.map((chat) => (
              <ChatItem key={chat.id} chat={chat} />
            ))}
          </ul>
        </div>
      ))}
      {pages.hasNextPage ? (
        <button
          type="button"
          onClick={() => void pages.fetchNextPage()}
          disabled={pages.isFetchingNextPage}
          className="nav-item w-full text-muted"
        >
          {pages.isFetchingNextPage ? "Loading..." : "Show more"}
        </button>
      ) : null}
    </Section>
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
      aria-label="Close sidebar"
      title={withHint("Close sidebar", "sidebar")}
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
 * shortcuts, and Sign out.
 */
function Account() {
  const user = useUser();
  const signOut = useSignOut();
  const navigate = useNavigate();
  const shell = useContext(ShellContext);
  return (
    <div className="flex min-h-11 items-center gap-2.5 pl-1.5">
      <span
        aria-hidden
        className="flex size-7 shrink-0 items-center justify-center rounded-full bg-accent/15 text-xs font-semibold text-accent"
      >
        {initials(user.displayName)}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium">{user.displayName}</span>
        <span className="block truncate text-xs text-muted">@{user.username}</span>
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
            label: "Keyboard shortcuts",
            icon: <LuKeyboard />,
            hint: "help",
            onSelect: () => shell?.openShortcuts(),
          },
          {
            key: "sign-out",
            label: "Sign out",
            icon: <LuLogOut />,
            onSelect: () => void signOut(),
          },
        ]}
      />
    </div>
  );
}

/**
 * The sidebar: New chat, Search, Projects, and Scheduled with its unread count; then folding
 * lists of projects (pinned, then the 5 most recent, each with a `+` for a new chat in it), pinned
 * chats, and recent chats grouped by day (schedule runs stay under Scheduled), each chat with a
 * `...` menu; and the account row with Settings, Keyboard shortcuts, and Sign out at the bottom.
 */
export function Sidebar() {
  const runs = useQuery({
    queryKey: keys.runs,
    queryFn: ({ signal }) => fetchChats({ scheduled: true, limit: RUNS_READ }, signal),
  });

  return (
    <nav aria-label="Main" className="flex h-full flex-col bg-surface">
      <div className="flex min-h-11 items-center gap-2 pr-1 pl-4 pointer-coarse:min-h-13">
        <img src="/icons/icon.svg" alt="" className="size-6" />
        <span className="flex-1 font-semibold tracking-tight">Copilot</span>
        <CloseButton />
      </div>
      <div className="px-2 pb-1">
        <Item to={path.home} icon={<LuSquarePen />} hint="newChat">
          New chat
        </Item>
        <Item to={path.search} icon={<LuSearch />} hint="search">
          Search
        </Item>
        <Item to={path.projects} icon={<LuFolders />}>
          Projects
        </Item>
        <Item
          to={path.scheduled}
          icon={<LuCalendarClock />}
          badge={unreadBadge(runs.data?.items ?? [])}
        >
          Scheduled
        </Item>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
        <Projects />
        <Pinned />
        <Recent />
      </div>
      <div className="border-t border-line px-2 py-1.5">
        <Account />
      </div>
    </nav>
  );
}
