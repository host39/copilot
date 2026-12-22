import type { MemoryResponse, ProjectResponse, UpdateMemoryRequest } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { deleteMemory, fetchMemories, updateMemory } from "@web/api/routes/memories";
import { fetchProjects } from "@web/api/routes/projects";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { Switch } from "@web/components/Form/Switch";
import MemoryForm from "@web/components/Memory/MemoryForm";
import {
  filterMemories,
  MEMORIES_MAX,
  type MemoryFilter,
  memorySource,
  type SourceFilter,
  useMemoriesChanged,
} from "@web/components/Memory/memories";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useSettingsQuery, useSwitches } from "@web/hooks/useSwitches";
import path from "@web/routes/path";
import { projectLabel } from "@web/routes/project/forms";
import { type ReactNode, useState } from "react";
import { LuPencil, LuTrash2 } from "react-icons/lu";
import { Link, useSearchParams } from "react-router-dom";

type RowProps = {
  memory: MemoryResponse;
  usedIn: string;
  busy: boolean;
  onChange: (body: UpdateMemoryRequest) => void;
  onEdit: () => void;
  onDelete: () => void;
};

/** One memory: a proposal waits for Accept or Dismiss, the others have their switch. */
export function MemoryRow({ memory, usedIn, busy, onChange, onEdit, onDelete }: RowProps) {
  const source = memorySource(memory);
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2.5 text-sm">
      <div className="min-w-0 flex-1 basis-40">
        <p className="break-words">{memory.content}</p>
        <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted">
          <Badge tone={source.tone}>{source.label}</Badge>
          {usedIn}
        </p>
      </div>
      {memory.accepted ? (
        <div className="flex items-center gap-1">
          <Switch
            className="mr-1"
            label={`Use "${memory.content}"`}
            hideLabel
            checked={memory.enabled}
            disabled={busy}
            onChange={(event) => onChange({ enabled: event.target.checked })}
          />
          <button
            type="button"
            className="icon-button"
            aria-label={`Edit "${memory.content}"`}
            title="Edit"
            onClick={onEdit}
          >
            <LuPencil aria-hidden />
          </button>
          <button
            type="button"
            className="icon-button hover:text-danger"
            aria-label={`Delete "${memory.content}"`}
            title="Delete"
            onClick={onDelete}
          >
            <LuTrash2 aria-hidden />
          </button>
        </div>
      ) : (
        <div className="flex gap-2">
          <Button disabled={busy} onClick={() => onChange({ accept: true })}>
            Accept
          </Button>
          <Button variant="secondary" disabled={busy} onClick={onDelete}>
            Dismiss
          </Button>
        </div>
      )}
    </li>
  );
}

/** How many memories each level holds, for the levels that have any. */
export function levelCounts(memories: MemoryResponse[], projects: ProjectResponse[]) {
  const count = (projectId: string | null) =>
    memories.filter((memory) => memory.projectId === projectId).length;
  return [
    { label: "All Chats", count: count(null) },
    ...projects
      .map((project) => ({ label: projectLabel(project), count: count(project.id) }))
      .filter((level) => level.count > 0),
  ];
}

/** Where a memory is used, in words. */
function usedIn(memory: MemoryResponse, projects: ProjectResponse[]): string {
  if (memory.projectId === null) return "All Chats";
  const project = projects.find((item) => item.id === memory.projectId);
  return project ? projectLabel(project) : "A Project";
}

function Filters({
  filter,
  projects,
  onChange,
}: {
  filter: MemoryFilter;
  projects: ProjectResponse[];
  onChange: (filter: MemoryFilter) => void;
}) {
  return (
    <div className="grid grid-cols-2 gap-3">
      <input
        type="search"
        value={filter.text}
        onChange={(event) => onChange({ ...filter, text: event.target.value })}
        aria-label="Search Memories"
        placeholder="Search Memories"
        className="field-input col-span-2 mt-0"
      />
      <Select
        label="Used In"
        value={filter.level}
        onChange={(event) => onChange({ ...filter, level: event.target.value })}
      >
        <option value="any">Anywhere</option>
        <option value="user">All Chats</option>
        {projects.map((project) => (
          <option key={project.id} value={project.id}>
            {projectLabel(project)}
          </option>
        ))}
      </Select>
      <Select
        label="Source"
        value={filter.source}
        onChange={(event) => onChange({ ...filter, source: event.target.value as SourceFilter })}
      >
        <option value="any">Any</option>
        <option value="you">You</option>
        <option value="model">Model, Accepted</option>
        <option value="proposed">Proposed</option>
      </Select>
    </div>
  );
}

/** What the list says when it is empty, and how full each level is. */
function Counts({
  memories,
  projects,
  shown,
}: {
  memories: MemoryResponse[];
  projects: ProjectResponse[];
  shown: number;
}) {
  return (
    <>
      {shown === 0 ? (
        <p className="text-sm text-muted">
          {memories.length === 0 ? "No memories yet." : "No memories match."}
        </p>
      ) : null}
      <dl className="grid gap-x-6 text-sm sm:grid-cols-2">
        {levelCounts(memories, projects).map((level) => (
          <div key={level.label} className="flex justify-between gap-3 border-t border-line py-2">
            <dt className="min-w-0 truncate text-muted">{level.label}</dt>
            <dd className="shrink-0">{`${level.count} of ${MEMORIES_MAX}`}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}

/** Whether chats use memories, and whether models may propose them. */
function Switches(): ReactNode {
  const settings = useSettingsQuery();
  const save = useSwitches();
  if (!settings.data) return null;
  return (
    <div className="space-y-3">
      {settings.data.memories ? null : (
        <p className="form-warning">
          Memory is off for you, so no chat uses these.{" "}
          <Link to={path.features} className="underline">
            Open Features
          </Link>
        </p>
      )}
      <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
      <Switch
        className="border-y border-line py-3"
        label="Let the Model Propose Memories"
        hint="A proposal waits here until you accept it. No chat uses it before."
        checked={settings.data.proposeMemories}
        disabled={save.isPending}
        onChange={(event) => save.mutate({ proposeMemories: event.target.checked })}
      />
    </div>
  );
}

/** Settings, Memory: every memory of the user, with the proposals first. */
export default function MemoryPage() {
  const [search] = useSearchParams();
  const [filter, setFilter] = useState<MemoryFilter>({
    text: "",
    level: search.get("project") ?? "any",
    source: "any",
  });
  const [form, setForm] = useState<MemoryResponse | "new" | null>(null);
  const [removing, setRemoving] = useState<MemoryResponse | null>(null);
  const changed = useMemoriesChanged();
  const memories = useQuery({
    queryKey: keys.memoryList({}),
    queryFn: ({ signal }) => fetchMemories({}, signal),
  });
  const projects = useQuery({
    queryKey: keys.projectList({}),
    queryFn: ({ signal }) => fetchProjects({}, signal),
  });
  const change = useMutation({
    mutationFn: ({ id, body }: { id: string; body: UpdateMemoryRequest }) => updateMemory(id, body),
    onSuccess: changed,
  });
  const remove = useMutation({
    mutationFn: (memory: MemoryResponse) => deleteMemory(memory.id),
    onSuccess: () => {
      setRemoving(null);
      return changed();
    },
  });
  const all = memories.data ?? [];
  const list = projects.data ?? [];
  const shown = filterMemories(all, filter);
  // A failed deletion shows in its question instead.
  const failure = change.error ?? (removing ? null : remove.error);
  return (
    <SettingsPage
      title="Memory"
      description="Short facts your chats know. A project's memories are used only in its chats."
      actions={<Button onClick={() => setForm("new")}>Add Memory</Button>}
    >
      <Switches />
      <QueryState query={memories}>
        <div className="space-y-4">
          <Filters filter={filter} projects={list} onChange={setFilter} />
          <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
          <ul className="divide-y divide-line border-y border-line empty:hidden">
            {shown.map((memory) => (
              <MemoryRow
                key={memory.id}
                memory={memory}
                usedIn={usedIn(memory, list)}
                busy={change.isPending || remove.isPending}
                onChange={(body) => change.mutate({ id: memory.id, body })}
                onEdit={() => setForm(memory)}
                onDelete={() => {
                  remove.reset();
                  // Dismissing a proposal loses nothing the user wrote.
                  if (memory.accepted) setRemoving(memory);
                  else remove.mutate(memory);
                }}
              />
            ))}
          </ul>
          <Counts memories={all} projects={list} shown={shown.length} />
        </div>
      </QueryState>

      <Modal
        open={form !== null}
        title={form === "new" ? "Add Memory" : "Edit Memory"}
        onClose={() => setForm(null)}
      >
        <MemoryForm
          memory={form === "new" || form === null ? undefined : form}
          projectId={filter.level === "any" || filter.level === "user" ? null : filter.level}
          onDone={() => setForm(null)}
        />
      </Modal>
      <ConfirmDialog
        open={removing !== null}
        title="Delete Memory?"
        confirm="Delete Memory"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onCancel={() => setRemoving(null)}
      >
        <p>{`"${removing?.content ?? ""}" is deleted. No chat uses it from its next message.`}</p>
      </ConfirmDialog>
    </SettingsPage>
  );
}
