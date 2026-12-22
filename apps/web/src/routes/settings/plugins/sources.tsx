import type { PluginSourceKind, PluginSourceResponse } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import {
  addSource,
  deleteSource,
  fetchSources,
  refreshSource,
  renameSource,
} from "@web/api/routes/plugins";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { Menu } from "@web/components/Menu/Menu";
import { refLabel, sourceProblems, usePluginsChanged } from "@web/components/Plugins/plugins";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useSubmit } from "@web/hooks/useSubmit";
import path from "@web/routes/path";
import { ago, plural } from "@web/routes/settings/format";
import { useState } from "react";
import { LuEllipsis, LuPencil, LuRefreshCw, LuTrash2 } from "react-icons/lu";
import { z } from "zod";

const KINDS: { value: PluginSourceKind; label: string; hint: string; example: string }[] = [
  {
    value: "marketplace",
    label: "Marketplace",
    hint: "A link to a JSON file that lists repositories.",
    example: "https://example.com/marketplace.json",
  },
  {
    value: "repository",
    label: "Repository",
    hint: "A GitHub repository, or a folder, with a copilot-plugins.json file.",
    example: "https://github.com/example/plugins",
  },
];

/** What the add form sends; a branch is only for a repository on GitHub. */
export const sourceSchema = z
  .object({
    kind: z.enum(["marketplace", "repository"]),
    url: z.string().trim().startsWith("https://", "Enter a link that starts with https://."),
    ref: z.string().trim(),
    name: z.string().trim(),
  })
  .transform(({ kind, url, ref, name }) => ({
    kind,
    link: { url, ...(ref ? { ref } : {}) },
    ...(name ? { name } : {}),
  }));

function AddForm({ onDone }: { onDone: () => void }) {
  const changed = usePluginsChanged();
  const [kind, setKind] = useState<PluginSourceKind>("marketplace");
  const [typed, setTyped] = useState(false);
  const form = useSubmit(sourceSchema, addSource, () => {
    changed();
    onDone();
  });
  useModalBusy(form.busy);
  useModalDirty(typed && !form.busy);
  const chosen = KINDS.find((item) => item.value === kind) ?? KINDS[0];
  return (
    <form
      noValidate
      className="space-y-4"
      onChange={() => setTyped(true)}
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const value = (name: string) => data.get(name) ?? "";
        void form.submit({ kind, url: value("url"), ref: value("ref"), name: value("name") });
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <fieldset>
        <legend className="field-label mb-1.5">Kind</legend>
        <div className="segments">
          {KINDS.map((item) => (
            <label key={item.value} className="segment">
              <input
                type="radio"
                name="kind"
                value={item.value}
                checked={kind === item.value}
                onChange={() => setKind(item.value)}
                className="sr-only"
              />
              {item.label}
            </label>
          ))}
        </div>
      </fieldset>
      <TextField
        label="Link"
        name="url"
        type="url"
        required
        autoComplete="off"
        data-autofocus
        placeholder={chosen?.example}
        hint={chosen?.hint}
        error={form.errors.url ?? form.errors.link ?? form.errors["link.url"]}
      />
      {kind === "repository" ? (
        <TextField
          label="Branch, Tag, or Commit (Optional)"
          name="ref"
          autoComplete="off"
          hint="Only for GitHub. The default branch without one."
          error={form.errors.ref ?? form.errors["link.ref"]}
        />
      ) : null}
      <TextField
        label="Name (Optional)"
        name="name"
        autoComplete="off"
        hint="The name in its file without one."
        error={form.errors.name}
      />
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onDone} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          Add Source
        </Button>
      </div>
    </form>
  );
}

const nameSchema = z.object({ name: z.string().trim().min(1, "Name is required.") });

function RenameForm({ source, onDone }: { source: PluginSourceResponse; onDone: () => void }) {
  const changed = usePluginsChanged();
  const form = useSubmit(
    nameSchema,
    ({ name }) => renameSource(source.id, name),
    () => {
      changed();
      onDone();
    }
  );
  useModalBusy(form.busy);
  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.submit({ name: new FormData(event.currentTarget).get("name") ?? "" });
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <TextField
        label="Name"
        name="name"
        autoComplete="off"
        data-autofocus
        defaultValue={source.name}
        error={form.errors.name}
      />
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

export function SourceRow({
  source,
  busy,
  onRefresh,
  onRename,
  onRemove,
}: {
  source: PluginSourceResponse;
  busy: boolean;
  onRefresh: () => void;
  onRename: () => void;
  onRemove: () => void;
}) {
  const count = source.catalogs.reduce((total, catalog) => total + catalog.plugins.length, 0);
  const problems = sourceProblems(source);
  return (
    <li className="space-y-2 py-3 text-sm">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="font-medium break-words">{source.name}</p>
          <p className="text-xs break-all text-muted">{refLabel(source.link)}</p>
          <p className="text-xs text-muted">
            {`${source.kind === "marketplace" ? "Marketplace" : "Repository"} · ${plural(count, "Plugin")} · Read ${ago(source.updatedAt)}`}
          </p>
        </div>
        <Button
          variant="secondary"
          busy={busy}
          onClick={onRefresh}
          aria-label={`Refresh ${source.name}`}
        >
          <LuRefreshCw aria-hidden />
          Refresh
        </Button>
        <Menu
          label={`${source.name} Actions`}
          trigger={
            <>
              <LuEllipsis aria-hidden />
              <span className="sr-only">{`${source.name} Actions`}</span>
            </>
          }
          items={[
            { key: "rename", label: "Rename", icon: <LuPencil />, onSelect: onRename },
            {
              key: "remove",
              label: "Remove",
              icon: <LuTrash2 />,
              tone: "danger",
              onSelect: onRemove,
            },
          ]}
        />
      </div>
      {problems.length > 0 ? (
        <details className="form-warning">
          <summary className="cursor-pointer">{plural(problems.length, "Problem")}</summary>
          <ul className="mt-1 list-disc space-y-1 pl-5">
            {problems.map((problem) => (
              <li key={problem} className="break-words">
                {problem}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </li>
  );
}

/** Settings, Plugins, Sources: the marketplaces and repositories the user added. */
export default function SourcesPage() {
  const changed = usePluginsChanged();
  const [adding, setAdding] = useState(false);
  const [renaming, setRenaming] = useState<PluginSourceResponse | null>(null);
  const [removing, setRemoving] = useState<PluginSourceResponse | null>(null);
  const sources = useQuery({
    queryKey: keys.pluginSources,
    queryFn: ({ signal }) => fetchSources(signal),
  });
  const refresh = useMutation({ mutationFn: refreshSource, onSuccess: changed });
  const remove = useMutation({
    mutationFn: (source: PluginSourceResponse) => deleteSource(source.id),
    onSuccess: () => {
      setRemoving(null);
      changed();
    },
  });
  const list = sources.data ?? [];

  return (
    <SettingsPage
      title="Plugin Sources"
      back={{ to: path.plugins, label: "Plugins" }}
      description="Where your plugins come from. Copilot lists none on its own, and checks none of them for you."
      actions={<Button onClick={() => setAdding(true)}>Add Source</Button>}
    >
      <div className="space-y-4">
        <FormAlert>{refresh.error ? describeError(refresh.error).message : null}</FormAlert>
        <QueryState query={sources}>
          {list.length === 0 ? (
            <p className="text-sm text-muted">No sources yet.</p>
          ) : (
            <ul className="divide-y divide-line border-y border-line">
              {list.map((source) => (
                <SourceRow
                  key={source.id}
                  source={source}
                  busy={refresh.isPending && refresh.variables === source.id}
                  onRefresh={() => refresh.mutate(source.id)}
                  onRename={() => setRenaming(source)}
                  onRemove={() => {
                    remove.reset();
                    setRemoving(source);
                  }}
                />
              ))}
            </ul>
          )}
        </QueryState>
      </div>
      <Modal open={adding} title="Add Source" onClose={() => setAdding(false)}>
        <AddForm onDone={() => setAdding(false)} />
      </Modal>
      <Modal open={renaming !== null} title="Rename Source" onClose={() => setRenaming(null)}>
        {renaming ? <RenameForm source={renaming} onDone={() => setRenaming(null)} /> : null}
      </Modal>
      <ConfirmDialog
        open={removing !== null}
        title="Remove Source?"
        confirm="Remove Source"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onCancel={() => setRemoving(null)}
      >
        <p>{`${removing?.name ?? "It"} is no longer listed. Plugins you installed from it stay.`}</p>
      </ConfirmDialog>
    </SettingsPage>
  );
}
