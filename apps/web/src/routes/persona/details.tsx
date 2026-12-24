import type { ChatSummaryResponse, PersonaDetailsResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { deletePersona, fetchPersona, updatePersona } from "@web/api/routes/personas";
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
import { KIND_LABELS } from "@web/components/Persona/roles";
import { QueryState } from "@web/components/Settings/QueryState";
import { useFeatures } from "@web/hooks/useFeatures";
import { useSubmit } from "@web/hooks/useSubmit";
import path, { link } from "@web/routes/path";
import { identitySchema, NAME_MAX_CHARS } from "@web/routes/persona/forms";
import {
  FilesTile,
  InstructionsTile,
  ModelTile,
  modelText,
  SchedulesTile,
  ToolsTile,
} from "@web/routes/persona/panels";
import { ago } from "@web/routes/settings/format";
import { lazy, Suspense, useState } from "react";
import { LuBot, LuPencil, LuPin, LuPinOff, LuPlus, LuSparkles, LuTrash2 } from "react-icons/lu";
import { Link, useNavigate } from "react-router-dom";

const PersonaRole = BUILD_SPECIALISTS
  ? lazy(() => import("@web/components/Persona/PersonaRole"))
  : null;
const PersonaMemories = BUILD_MEMORY
  ? lazy(() => import("@web/components/Memory/PersonaMemories"))
  : null;
const PersonaAccess = BUILD_RETRIEVAL
  ? lazy(() => import("@web/components/Access/PersonaAccess"))
  : null;
const PersonaPlugins = BUILD_PLUGINS
  ? lazy(() => import("@web/components/Plugins/PersonaPlugins"))
  : null;

/** The cards of an assistant or agent, those of a feature only while the server has it on. */
function Tiles({ persona }: { persona: PersonaDetailsResponse }) {
  const features = useFeatures();
  return (
    <Suspense fallback={null}>
      {features.specialists && PersonaRole ? <PersonaRole persona={persona} /> : null}
      <InstructionsTile persona={persona} />
      <FilesTile persona={persona} />
      {features.memory && PersonaMemories ? <PersonaMemories persona={persona} /> : null}
      <ToolsTile persona={persona} />
      <ModelTile persona={persona} />
      {features.retrieval && PersonaAccess ? <PersonaAccess persona={persona} /> : null}
      {features.plugins && PersonaPlugins ? <PersonaPlugins persona={persona} /> : null}
      <SchedulesTile persona={persona} />
    </Suspense>
  );
}

function RenameForm({ persona, onDone }: { persona: PersonaDetailsResponse; onDone: () => void }) {
  const client = useQueryClient();
  const form = useSubmit(
    identitySchema(persona),
    async (body) => (Object.keys(body).length === 0 ? persona : updatePersona(persona.id, body)),
    () => {
      void client.invalidateQueries({ queryKey: keys.personas });
      void client.invalidateQueries({ queryKey: keys.chats });
      onDone();
    }
  );
  const [renamed, setRenamed] = useState(false);
  const [icon, setIcon] = useState(persona.icon);
  useModalBusy(form.busy);
  useModalDirty(renamed || icon !== persona.icon);
  return (
    <form
      noValidate
      className="space-y-4"
      onChange={(event) => {
        const data = new FormData(event.currentTarget);
        setRenamed(data.get("name") !== persona.name);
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
        defaultValue={persona.name}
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

function Chats({ persona }: { persona: PersonaDetailsResponse }) {
  const pages = useChatPages({ personaId: persona.id, main: false, closed: false });
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const modelName = (chat: ChatSummaryResponse) =>
    chat.scheduleId
      ? "Scheduled"
      : (models.data?.find((model) => model.id === chat.modelId)?.displayName ?? "");
  return (
    <section aria-labelledby="persona-chats" className="space-y-3">
      <h2 id="persona-chats" className="sr-only">
        Threads
      </h2>
      <FormAlert>{pages.isError ? describeError(pages.error).message : null}</FormAlert>
      {pages.isSuccess && pages.chats.length === 0 ? (
        <div className="empty-state text-sm">
          <p className="font-medium">No Threads Yet</p>
          <Link to={link.newThread(persona.id)} className="text-link">
            Start a Thread
          </Link>
        </div>
      ) : null}
      {pages.chats.length > 0 ? (
        <table className="w-full table-fixed text-left text-sm">
          <thead className="border-b border-line text-xs text-muted">
            <tr>
              <th scope="col" className="px-2.5 py-2 font-semibold">
                Thread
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

/** The heading with the default model, a menu (Pin, Rename, Delete), and the New Thread button. */
function Header({ persona }: { persona: PersonaDetailsResponse }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const noun = KIND_LABELS[persona.kind];
  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const pin = useMutation({
    mutationFn: (pinned: boolean) => updatePersona(persona.id, { pinned }),
    onSuccess: () => void client.invalidateQueries({ queryKey: keys.personas }),
  });
  const remove = useMutation({
    mutationFn: () => deletePersona(persona.id),
    onSuccess: () => {
      client.removeQueries({ queryKey: keys.persona(persona.id) });
      void client.invalidateQueries({ queryKey: keys.personas });
      void client.invalidateQueries({ queryKey: keys.chats });
      navigate(path.home, { replace: true });
    },
  });

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <span aria-hidden className="flex size-11 shrink-0 items-center justify-center text-3xl">
            {persona.icon ||
              (persona.kind === "assistant" ? (
                <LuBot className="text-muted" />
              ) : (
                <LuSparkles className="text-muted" />
              ))}
          </span>
          <div className="min-w-0">
            <h1 className="page-title break-words">{persona.name}</h1>
            {persona.defaultModelId ? (
              <p className="text-sm text-muted">{`Default Model ${modelText(persona, models.data)}`}</p>
            ) : null}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2 max-sm:flex-row-reverse">
          <Menu
            label={`${noun} Actions`}
            items={[
              {
                key: "pin",
                label: persona.pinned ? "Unpin" : "Pin to the Sidebar",
                icon: persona.pinned ? <LuPinOff /> : <LuPin />,
                onSelect: () => pin.mutate(!persona.pinned),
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
          <Link to={link.newThread(persona.id)} className="button-link">
            <LuPlus aria-hidden />
            New Thread
          </Link>
        </div>
      </div>
      <FormAlert>{pin.error ? describeError(pin.error).message : null}</FormAlert>

      <Modal open={renaming} title={`Rename ${noun}`} onClose={() => setRenaming(false)}>
        <RenameForm persona={persona} onDone={() => setRenaming(false)} />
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
          {persona.name} is deleted with its threads, files, and schedules. This cannot be undone.
        </p>
      </ConfirmDialog>
    </>
  );
}

type Tab = "chats" | "persona";

const TABS: readonly [Tab, string][] = [
  ["chats", "Threads"],
  ["persona", "Details"],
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
 * An assistant or agent: its name and icon, its chats, and beside them (a tab on phones) a card for each thing
 * its chats share: instructions, files, tools, the default model, and what optional features add.
 */
export function PersonaDetails({ id }: { id: string }) {
  const persona = useQuery({
    queryKey: keys.persona(id),
    queryFn: ({ signal }) => fetchPersona(id, signal),
  });
  const [tab, setTab] = useState<Tab>("chats");
  const data = persona.data;
  const shown = (value: Tab) => (tab === value ? "block" : "hidden");

  return (
    <section className="screen max-w-6xl">
      <PageTitle page={data ? data.name : "Assistant"} />
      <QueryState query={persona} back={{ to: path.home, label: "Your Assistant" }}>
        {data ? (
          <>
            <Header persona={data} />
            <div
              role="tablist"
              aria-label={KIND_LABELS[data.kind]}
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
                document.getElementById(`persona-tab-${next}`)?.focus();
              }}
            >
              {TABS.map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="tab"
                  id={`persona-tab-${value}`}
                  aria-selected={tab === value}
                  aria-controls={`persona-panel-${value}`}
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
                id="persona-panel-chats"
                role="tabpanel"
                aria-labelledby="persona-tab-chats"
                className={`${shown("chats")} min-w-0 lg:block`}
              >
                <Chats persona={data} />
              </div>
              <aside
                id="persona-panel-persona"
                role="tabpanel"
                aria-labelledby="persona-tab-persona"
                className={`${shown("persona")} min-w-0 space-y-3 lg:block`}
              >
                <Tiles persona={data} />
              </aside>
            </div>
          </>
        ) : null}
      </QueryState>
    </section>
  );
}
