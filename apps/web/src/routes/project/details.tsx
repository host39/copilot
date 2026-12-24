import type { ChatSummaryResponse, ProjectDetailsResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { deleteProject, fetchProject, updateProject } from "@web/api/routes/projects";
import Button from "@web/components/Button/Button";
import { ChatDots, chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { IconField } from "@web/components/EmojiPicker/IconField";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { Menu } from "@web/components/Menu/Menu";
import { QueryState } from "@web/components/Settings/QueryState";
import { useFeatures } from "@web/hooks/useFeatures";
import { useRoles } from "@web/hooks/useRoles";
import { useSubmit } from "@web/hooks/useSubmit";
import { newChatLink } from "@web/routes/home/draft";
import path, { link } from "@web/routes/path";
import { identitySchema, NAME_MAX_CHARS } from "@web/routes/project/forms";
import {
  FilesTile,
  InstructionsTile,
  ModelTile,
  modelText,
  SchedulesTile,
  ToolsTile,
} from "@web/routes/project/panels";
import { ago } from "@web/routes/settings/format";
import { lazy, Suspense, useState } from "react";
import {
  LuArrowLeft,
  LuBot,
  LuFolder,
  LuPencil,
  LuPin,
  LuPinOff,
  LuPlus,
  LuTrash2,
} from "react-icons/lu";
import { Link, useNavigate } from "react-router-dom";

const ProjectRole = BUILD_SPECIALISTS
  ? lazy(() => import("@web/components/Specialists/ProjectRole"))
  : null;
const ProjectMemories = BUILD_MEMORY
  ? lazy(() => import("@web/components/Memory/ProjectMemories"))
  : null;
const ProjectAccess = BUILD_RETRIEVAL
  ? lazy(() => import("@web/components/Access/ProjectAccess"))
  : null;
const ProjectPlugins = BUILD_PLUGINS
  ? lazy(() => import("@web/components/Plugins/ProjectPlugins"))
  : null;

/** The project's cards, those of a feature only while the server has it on. */
function Tiles({ project }: { project: ProjectDetailsResponse }) {
  const features = useFeatures();
  return (
    <Suspense fallback={null}>
      {features.specialists && ProjectRole ? <ProjectRole project={project} /> : null}
      <InstructionsTile project={project} />
      <FilesTile project={project} />
      {features.memory && ProjectMemories ? <ProjectMemories project={project} /> : null}
      <ToolsTile project={project} />
      <ModelTile project={project} />
      {features.retrieval && ProjectAccess ? <ProjectAccess project={project} /> : null}
      {features.plugins && ProjectPlugins ? <ProjectPlugins project={project} /> : null}
      <SchedulesTile project={project} />
    </Suspense>
  );
}

function RenameForm({ project, onDone }: { project: ProjectDetailsResponse; onDone: () => void }) {
  const client = useQueryClient();
  const form = useSubmit(
    identitySchema(project),
    async (body) => (Object.keys(body).length === 0 ? project : updateProject(project.id, body)),
    () => {
      void client.invalidateQueries({ queryKey: keys.projects });
      void client.invalidateQueries({ queryKey: keys.chats });
      onDone();
    }
  );
  const [renamed, setRenamed] = useState(false);
  const [icon, setIcon] = useState(project.icon);
  useModalBusy(form.busy);
  useModalDirty(renamed || icon !== project.icon);
  return (
    <form
      noValidate
      className="space-y-4"
      onChange={(event) => {
        const data = new FormData(event.currentTarget);
        setRenamed(data.get("name") !== project.name);
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        void form.submit({ name: data.get("name") ?? "", icon: data.get("icon") ?? "" });
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <TextField
        label="Name"
        name="name"
        defaultValue={project.name}
        maxLength={NAME_MAX_CHARS}
        autoComplete="off"
        error={form.errors.name}
      />
      <IconField value={icon} onChange={setIcon} error={form.errors.icon} />
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onDone} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy}>
          Save
        </Button>
      </div>
    </form>
  );
}

function Chats({ project }: { project: ProjectDetailsResponse }) {
  const pages = useChatPages({ projectId: project.id });
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const modelName = (chat: ChatSummaryResponse) =>
    chat.scheduleId
      ? "Scheduled"
      : (models.data?.find((model) => model.id === chat.modelId)?.displayName ?? "");
  return (
    <section aria-labelledby="project-chats" className="space-y-3">
      <h2 id="project-chats" className="sr-only">
        Chats
      </h2>
      <FormAlert>{pages.isError ? describeError(pages.error).message : null}</FormAlert>
      {pages.isSuccess && pages.chats.length === 0 ? (
        <div className="empty-state text-sm">
          <p className="font-medium">No Chats Yet</p>
          <Link to={newChatLink(project.id)} className="text-link">
            Start a Chat
          </Link>
        </div>
      ) : null}
      {pages.chats.length > 0 ? (
        <table className="w-full table-fixed text-left text-sm">
          <thead className="border-b border-line text-xs text-muted">
            <tr>
              <th scope="col" className="px-2.5 py-2 font-semibold">
                Chat
              </th>
              <th scope="col" className="hidden w-44 px-2.5 py-2 font-semibold sm:table-cell">
                Model
              </th>
              <th scope="col" className="w-32 px-2.5 py-2 text-right font-semibold">
                Last Message
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-line">
            {pages.chats.map((chat) => (
              <tr key={chat.id} className="relative hover:bg-raised">
                <td className="px-2.5 py-2.5">
                  <span className="flex items-center gap-2">
                    <Link
                      to={link.chat(chat.id)}
                      // The whole row is the link.
                      className="min-w-0 truncate font-medium after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
                    >
                      {chatTitle(chat)}
                    </Link>
                    <ChatDots chat={chat} />
                  </span>
                </td>
                <td className="hidden truncate px-2.5 py-2.5 text-muted sm:table-cell">
                  {modelName(chat)}
                </td>
                <td className="px-2.5 py-2.5 text-right text-muted">{ago(chat.updatedAt)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
      {pages.hasNextPage ? (
        <Button
          variant="secondary"
          busy={pages.isFetchingNextPage}
          onClick={() => void pages.fetchNextPage()}
        >
          Show More
        </Button>
      ) : null}
    </section>
  );
}

/** The heading with the default model, a menu (Pin, Rename, Delete), and the new chat button. */
function Header({ project }: { project: ProjectDetailsResponse }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const roles = useRoles();
  const assistant = roles.data?.some(
    (role) => role.projectId === project.id && role.tier === "assistant"
  );
  const noun = assistant ? "Assistant" : "Project";
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const pin = useMutation({
    mutationFn: (pinned: boolean) => updateProject(project.id, { pinned }),
    onSuccess: () => void client.invalidateQueries({ queryKey: keys.projects }),
  });
  const remove = useMutation({
    mutationFn: () => deleteProject(project.id),
    onSuccess: () => {
      client.removeQueries({ queryKey: keys.project(project.id) });
      void client.invalidateQueries({ queryKey: keys.projects });
      void client.invalidateQueries({ queryKey: keys.chats });
      navigate(path.projects, { replace: true });
    },
  });

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <span aria-hidden className="flex size-11 shrink-0 items-center justify-center text-3xl">
            {project.icon ||
              (assistant ? <LuBot className="text-muted" /> : <LuFolder className="text-muted" />)}
          </span>
          <div className="min-w-0">
            <h1 className="page-title break-words">{project.name}</h1>
            {project.defaultModelId ? (
              <p className="text-sm text-muted">{`Default Model ${modelText(project, models.data)}`}</p>
            ) : null}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2 max-sm:flex-row-reverse">
          <Menu
            label={`${noun} Actions`}
            items={[
              {
                key: "pin",
                label: project.pinned ? "Unpin" : "Pin to the Sidebar",
                icon: project.pinned ? <LuPinOff /> : <LuPin />,
                onSelect: () => pin.mutate(!project.pinned),
              },
              {
                key: "rename",
                label: "Rename",
                icon: <LuPencil />,
                onSelect: () => setRenaming(true),
              },
              {
                key: "delete",
                label: "Delete",
                icon: <LuTrash2 />,
                tone: "danger",
                onSelect: () => {
                  remove.reset();
                  setDeleting(true);
                },
              },
            ]}
          />
          <Link to={newChatLink(project.id)} className="button-link">
            <LuPlus aria-hidden />
            {assistant ? "New Chat" : "New Chat in Project"}
          </Link>
        </div>
      </div>
      <FormAlert>{pin.error ? describeError(pin.error).message : null}</FormAlert>

      <Modal open={renaming} title={`Rename ${noun}`} onClose={() => setRenaming(false)}>
        <RenameForm project={project} onDone={() => setRenaming(false)} />
      </Modal>
      <ConfirmDialog
        open={deleting}
        title={`Delete ${noun}?`}
        confirm={`Delete ${noun}`}
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => setDeleting(false)}
      >
        <p>
          {project.name} is deleted with its chats, files, and schedules. This cannot be undone.
        </p>
      </ConfirmDialog>
    </>
  );
}

type Tab = "chats" | "project";

const TABS: readonly [Tab, string][] = [
  ["chats", "Chats"],
  ["project", "Details"],
];

/**
 * The tab a key moves to in a tab list (the ARIA tabs pattern): Left and Right step and wrap
 * around, Home and End go to the ends. `undefined` for any other key.
 */
export function nextTab<T>(key: string, current: T, tabs: readonly T[]): T | undefined {
  const index = tabs.indexOf(current);
  switch (key) {
    case "ArrowRight":
      return tabs[(index + 1) % tabs.length];
    case "ArrowLeft":
      return tabs[(index - 1 + tabs.length) % tabs.length];
    case "Home":
      return tabs[0];
    case "End":
      return tabs[tabs.length - 1];
    default:
      return undefined;
  }
}

/**
 * A project: its name and icon, its chats, and beside them (a tab on phones) a card for each thing
 * its chats share: instructions, files, tools, the default model, and what optional features add.
 */
export function ProjectDetails({ id }: { id: string }) {
  const project = useQuery({
    queryKey: keys.project(id),
    queryFn: ({ signal }) => fetchProject(id, signal),
  });
  const [tab, setTab] = useState<Tab>("chats");
  const data = project.data;
  const shown = (value: Tab) => (tab === value ? "block" : "hidden");

  return (
    <section className="screen max-w-6xl">
      <PageTitle page={data ? data.name : "Project"} />
      <Link to={path.projects} className="back-link">
        <LuArrowLeft aria-hidden />
        Projects
      </Link>
      <QueryState query={project} back={{ to: path.projects, label: "All Projects" }}>
        {data ? (
          <>
            <Header project={data} />
            <div
              role="tablist"
              aria-label="Project"
              className="mt-4 flex gap-1 border-b border-line pb-2 lg:hidden"
              onKeyDown={(event) => {
                const next = nextTab(
                  event.key,
                  tab,
                  TABS.map(([value]) => value)
                );
                if (next === undefined) return;
                event.preventDefault();
                setTab(next);
                document.getElementById(`project-tab-${next}`)?.focus();
              }}
            >
              {TABS.map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="tab"
                  id={`project-tab-${value}`}
                  aria-selected={tab === value}
                  aria-controls={`project-panel-${value}`}
                  tabIndex={tab === value ? 0 : -1}
                  onClick={() => setTab(value)}
                  className="nav-item aria-selected:bg-raised aria-selected:font-medium"
                >
                  {label}
                </button>
              ))}
            </div>

            <div className="mt-4 grid gap-6 lg:grid-cols-[minmax(0,1fr)_24rem]">
              <div
                id="project-panel-chats"
                role="tabpanel"
                aria-labelledby="project-tab-chats"
                className={`${shown("chats")} min-w-0 lg:block`}
              >
                <Chats project={data} />
              </div>
              <aside
                id="project-panel-project"
                role="tabpanel"
                aria-labelledby="project-tab-project"
                className={`${shown("project")} min-w-0 space-y-3 lg:block`}
              >
                <Tiles project={data} />
              </aside>
            </div>
          </>
        ) : null}
      </QueryState>
    </section>
  );
}
