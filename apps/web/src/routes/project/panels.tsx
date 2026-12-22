// The project page's cards: instructions, files, default model and reasoning, tools, and schedules.
// Each shows what is set, and opens a form that saves only what changed. The cards of optional
// features are in their own folders (`components/Memory/ProjectMemories` and the like).

import type {
  BuiltinTool,
  ModelResponse,
  ProjectDetailsResponse,
  ProjectResponse,
  ReasoningLevel,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchProjectFiles } from "@web/api/routes/files";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { updateProject } from "@web/api/routes/projects";
import { fetchSchedules } from "@web/api/routes/schedules";
import { fetchToolServers } from "@web/api/routes/tool-servers";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextArea } from "@web/components/Form/TextArea";
import { groupModels, levelLabel, reasoningLevels } from "@web/components/ModelPicker/models";
import { CapacityBar, FilePanel } from "@web/components/Project/FilePanel";
import { ProjectTile, TileLines } from "@web/components/Project/ProjectTile";
import { AssistantBadge, ScheduleState } from "@web/components/Schedule/controls";
import { useSharedToolServers } from "@web/hooks/useSharedToolServers";
import path, { link } from "@web/routes/path";
import { instructionsBody, modelBody, toolsBody } from "@web/routes/project/forms";
import { newScheduleLink } from "@web/routes/schedule/draft";
import { needsSetup } from "@web/routes/settings/tool-server/sign-in";
import { useState } from "react";
import { LuPlus } from "react-icons/lu";
import { Link } from "react-router-dom";

/** Saves a project change and refreshes the project's queries (the capacity bar follows the model). */
function useSave(project: ProjectResponse, onDone: () => void) {
  const client = useQueryClient();
  const save = useMutation({
    mutationFn: async (body: Parameters<typeof updateProject>[1]) =>
      Object.keys(body).length === 0 ? project : updateProject(project.id, body),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.projects });
      onDone();
    },
  });
  useModalBusy(save.isPending);
  return save;
}

type FormProps<P = ProjectResponse> = {
  project: P;
  /** Closes the form's dialog. */
  onDone: () => void;
};

function Footer({
  busy,
  error,
  onCancel,
}: {
  busy: boolean;
  error: unknown;
  onCancel: () => void;
}) {
  return (
    <div className="space-y-3">
      <FormAlert>{error ? describeError(error).message : null}</FormAlert>
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Save
        </Button>
      </div>
    </div>
  );
}

function InstructionsForm({ project, onDone }: FormProps) {
  const save = useSave(project, onDone);
  const [typed, setTyped] = useState(false);
  useModalDirty(typed && !save.isPending);
  return (
    <form
      noValidate
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        const text = new FormData(event.currentTarget).get("instructions");
        save.mutate(instructionsBody(project, typeof text === "string" ? text : ""));
      }}
    >
      <TextArea
        label="Instructions"
        name="instructions"
        rows={12}
        defaultValue={project.instructions}
        onChange={() => setTyped(true)}
        data-autofocus
        hint="Every chat in this project starts with these, before the chat's own instructions."
        className="min-h-40"
      />
      <Footer busy={save.isPending} error={save.error} onCancel={onDone} />
    </form>
  );
}

function ModelForm({ project, onDone }: FormProps<ProjectDetailsResponse>) {
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const save = useSave(project, onDone);
  const [modelId, setModelId] = useState<string | null>(project.defaultModelId);
  const [reasoning, setReasoning] = useState<ReasoningLevel | null>(project.reasoning);
  const list = models.data ?? [];
  const model = list.find((item) => item.id === modelId);
  const levels = model ? reasoningLevels(model) : [];
  const missing = modelId !== null && models.isSuccess && !model;

  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        const level = reasoning !== null && levels.includes(reasoning) ? reasoning : null;
        save.mutate(modelBody(project, modelId, model ? level : reasoning));
      }}
    >
      <Select
        label="Default Model"
        value={modelId ?? ""}
        disabled={!models.isSuccess}
        onChange={(event) => setModelId(event.target.value || null)}
        hint={
          missing
            ? "This model is turned off or no longer listed. Choose another one."
            : "New chats in this project start with it. Its context window sets the files' capacity bar."
        }
      >
        <option value="">The Usual Default</option>
        {missing ? <option value={modelId ?? ""}>Unavailable Model</option> : null}
        {groupModels(list).map((group) => (
          <optgroup key={group.providerId} label={group.provider}>
            {group.models.map((item) => (
              <option key={item.id} value={item.id}>
                {item.displayName}
              </option>
            ))}
          </optgroup>
        ))}
      </Select>
      {model && levels.length > 0 ? (
        <Select
          label="Reasoning"
          value={reasoning !== null && levels.includes(reasoning) ? reasoning : ""}
          onChange={(event) => setReasoning((event.target.value || null) as ReasoningLevel | null)}
          hint="Chats in this project use this level unless they choose their own."
        >
          <option value="">{levelLabel(null, model)}</option>
          {levels.map((level) => (
            <option key={level} value={level}>
              {levelLabel(level)}
            </option>
          ))}
        </Select>
      ) : null}
      <FormAlert>{models.isError ? describeError(models.error).message : null}</FormAlert>
      <Footer busy={save.isPending} error={save.error} onCancel={onDone} />
    </form>
  );
}

const BUILTIN: { name: BuiltinTool; label: string; hint: string }[] = [
  {
    name: "schedules",
    label: "Schedules",
    hint: "Lets the assistant schedule prompts, list them, and cancel them. Scheduling and cancelling always ask first.",
  },
];

function ToolsForm({ project, onDone }: FormProps) {
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const shared = useSharedToolServers();
  const save = useSave(project, onDone);
  const [chosen, setChosen] = useState<string[]>(project.toolServerIds);
  const [builtin, setBuiltin] = useState<BuiltinTool[]>(project.builtinTools);
  const toggle = <T,>(list: T[], value: T, on: boolean) =>
    on ? [...list.filter((item) => item !== value), value] : list.filter((item) => item !== value);

  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(toolsBody(project, chosen, builtin));
      }}
    >
      <fieldset className="space-y-2">
        <legend className="field-label mb-2">Tool Servers</legend>
        {servers.isSuccess && servers.data.length === 0 && (shared.data ?? []).length === 0 ? (
          <p className="text-sm text-muted">
            No tool servers yet.{" "}
            <Link to={path.toolServerNew} className="text-link">
              Add Tool Server
            </Link>
          </p>
        ) : null}
        {(servers.data ?? []).map((server) => (
          <label key={server.id} className="choice-card items-center gap-3">
            <input
              type="checkbox"
              checked={chosen.includes(server.id)}
              onChange={(event) => setChosen(toggle(chosen, server.id, event.target.checked))}
            />
            <span className="row-label">{server.name}</span>
            {server.shared ? <Badge tone="accent">Shared</Badge> : null}
            {server.enabled ? null : <Badge>Off</Badge>}
            {server.reviewRequired ? <Badge tone="warn">Review</Badge> : null}
          </label>
        ))}
        {(shared.data ?? []).map((server) => (
          <label key={server.id} className="choice-card items-center gap-3">
            <input
              type="checkbox"
              checked={chosen.includes(server.id)}
              onChange={(event) => setChosen(toggle(chosen, server.id, event.target.checked))}
            />
            <span className="row-label">{server.name}</span>
            <Badge tone="accent">Shared</Badge>
            {server.enabled ? null : <Badge>Off</Badge>}
            {needsSetup(server) ? <Badge tone="warn">Needs Your Credentials</Badge> : null}
          </label>
        ))}
        <FormAlert>{servers.isError ? describeError(servers.error).message : null}</FormAlert>
      </fieldset>
      <fieldset className="space-y-2">
        <legend className="field-label mb-2">Built-In Tools</legend>
        {BUILTIN.map((tool) => (
          <label key={tool.name} className="choice-card items-start gap-3">
            <input
              type="checkbox"
              className="mt-1"
              checked={builtin.includes(tool.name)}
              onChange={(event) => setBuiltin(toggle(builtin, tool.name, event.target.checked))}
            />
            <span>
              <span className="block font-medium">{tool.label}</span>
              <span className="block text-muted">{tool.hint}</span>
            </span>
          </label>
        ))}
      </fieldset>
      <p className="text-sm text-muted">A chat can add or remove servers for itself.</p>
      <Footer busy={save.isPending} error={save.error} onCancel={onDone} />
    </form>
  );
}

/** The project's system prompt. */
export function InstructionsTile({ project }: { project: ProjectResponse }) {
  return (
    <ProjectTile
      title="Instructions"
      placement="large"
      form={(close) => <InstructionsForm project={project} onDone={close} />}
    >
      {project.instructions ? (
        <p className="line-clamp-6 break-words whitespace-pre-wrap">{project.instructions}</p>
      ) : (
        <p className="text-muted">Every chat in this project starts with these.</p>
      )}
    </ProjectTile>
  );
}

/** The project's files, and how much of the model's context the included ones take. */
export function FilesTile({ project }: { project: ProjectDetailsResponse }) {
  const files = useQuery({
    queryKey: keys.projectFiles(project.id),
    queryFn: ({ signal }) => fetchProjectFiles(project.id, signal),
  });
  return (
    <ProjectTile
      title="Files"
      action="Manage"
      placement="large"
      form={() => <FilePanel project={project} />}
    >
      <FormAlert>{files.isError ? describeError(files.error).message : null}</FormAlert>
      <TileLines
        empty={files.isPending ? "Loading..." : "No files yet."}
        items={(files.data ?? []).map((file) => ({
          key: file.id,
          name: file.name,
          mark: file.included ? <Badge tone="ok">In Context</Badge> : <Badge>Not in Context</Badge>,
        }))}
      />
      {(files.data ?? []).length > 0 ? (
        <div className="mt-2">
          <CapacityBar
            capacity={project.capacity}
            files={files.data ?? []}
            hasModel={project.defaultModelId !== null}
          />
        </div>
      ) : null}
    </ProjectTile>
  );
}

/** The project's default model in words: "Claude Sonnet, Medium Reasoning". */
export function modelText(
  project: Pick<ProjectResponse, "defaultModelId" | "reasoning">,
  models: ModelResponse[] | undefined
): string {
  if (project.defaultModelId === null) return "The Usual Default";
  if (!models) return "Loading...";
  const model = models.find((item) => item.id === project.defaultModelId);
  if (!model) return "Unavailable Model";
  return project.reasoning === null
    ? model.displayName
    : `${model.displayName}, ${levelLabel(project.reasoning)} Reasoning`;
}

/** The model new chats start with, which also sets the capacity bar's window. */
export function ModelTile({ project }: { project: ProjectDetailsResponse }) {
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  return (
    <ProjectTile
      title="Default Model"
      form={(close) => <ModelForm project={project} onDone={close} />}
    >
      <p className="text-muted">{modelText(project, models.data)}</p>
    </ProjectTile>
  );
}

/** The tool servers and built-in tools every chat of the project uses. */
export function ToolsTile({ project }: { project: ProjectResponse }) {
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const shared = useSharedToolServers();
  const all = [...(servers.data ?? []), ...(shared.data ?? [])];
  return (
    <ProjectTile title="Tools" form={(close) => <ToolsForm project={project} onDone={close} />}>
      <TileLines
        empty={servers.isPending ? "Loading..." : "No tools."}
        items={[
          ...all
            .filter((server) => project.toolServerIds.includes(server.id))
            .map((server) => ({
              key: server.id,
              name: server.name,
              mark: server.enabled ? undefined : <Badge>Off</Badge>,
            })),
          ...BUILTIN.filter((tool) => project.builtinTools.includes(tool.name)).map((tool) => ({
            key: tool.name,
            name: tool.label,
            mark: <Badge>Built-In</Badge>,
          })),
        ]}
      />
    </ProjectTile>
  );
}

/** The project's schedules, each with its next run and status, and New Schedule. */
export function SchedulesTile({ project }: { project: ProjectResponse }) {
  const schedules = useQuery({
    queryKey: keys.scheduleList({ projectId: project.id }),
    queryFn: ({ signal }) => fetchSchedules({ projectId: project.id }, signal),
  });
  const list = schedules.data ?? [];
  return (
    <ProjectTile title="Schedules">
      <div className="space-y-3">
        {schedules.isError ? <FormAlert>{describeError(schedules.error).message}</FormAlert> : null}
        {schedules.isSuccess && list.length === 0 ? (
          <p className="text-sm text-muted">
            No schedules. A schedule runs a prompt in this project at set times.
          </p>
        ) : null}
        {list.length > 0 ? (
          <ul className="space-y-3">
            {list.map((schedule) => (
              <li key={schedule.id} className="space-y-1">
                <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
                  <Link to={link.schedule(schedule.id)} className="text-link">
                    {schedule.name}
                  </Link>
                  <AssistantBadge schedule={schedule} />
                </p>
                <p className="text-xs text-muted">{schedule.description}</p>
                <ScheduleState schedule={schedule} />
              </li>
            ))}
          </ul>
        ) : null}
        <Link to={newScheduleLink({ projectId: project.id })} className="button-quiet">
          <LuPlus aria-hidden />
          New Schedule
        </Link>
      </div>
    </ProjectTile>
  );
}
