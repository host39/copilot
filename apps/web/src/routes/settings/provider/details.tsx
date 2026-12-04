import type { ProviderDetailsResponse, ProviderResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import {
  deleteProvider,
  detectProviderApi,
  fetchProvider,
  fetchProviderModels,
  refreshProvider,
  updateProvider,
} from "@web/api/routes/providers";
import { isAdmin, useUser } from "@web/auth/session";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { Switch } from "@web/components/Form/Switch";
import { TextField } from "@web/components/Form/TextField";
import { ApiPicker, apiLabel } from "@web/components/Settings/ApiPicker";
import { HeaderRows } from "@web/components/Settings/HeaderRows";
import { ModelRow } from "@web/components/Settings/ModelRow";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { TagEditor } from "@web/components/Tags/TagEditor";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import path from "@web/routes/path";
import type { HeaderRow } from "@web/routes/settings/headers";
import { ProviderAccess } from "@web/routes/settings/provider/access";
import {
  choosesApi,
  connectionSchema,
  detectsApi,
  dropsHeaders,
  dropsKey,
  headersSchema,
} from "@web/routes/settings/provider/connection";
import { filterModels, type Show, usageText } from "@web/routes/settings/provider/models";
import {
  type ConnectState,
  HEADERS_HINT,
  presetLabel,
  refreshSummary,
  TAGS_HINT,
} from "@web/routes/settings/providers/presets";
import { useState } from "react";
import { LuChevronRight, LuRefreshCw, LuSearch } from "react-icons/lu";
import { useLocation, useNavigate } from "react-router-dom";

/** Models shown at a time; "Show more" adds this many. */
const MODELS_PAGE = 50;

const BACK = { to: path.providers, label: "Providers" };

/** Marks the connection's details, the provider list, and the model picker as stale. */
function useStale() {
  const client = useQueryClient();
  return () => {
    void client.invalidateQueries({ queryKey: keys.providers });
    void client.invalidateQueries({ queryKey: keys.models });
  };
}

/** Shows a saved connection at once (its details keep their usage counts), then refetches. */
function useStore(id: string) {
  const client = useQueryClient();
  const stale = useStale();
  return (saved: ProviderResponse) => {
    client.setQueryData<ProviderDetailsResponse>(
      keys.provider(id),
      (old) => old && { ...old, ...saved }
    );
    stale();
  };
}

function KeyBadge({ provider }: { provider: ProviderResponse }) {
  switch (provider.key) {
    case "set":
      return <Badge tone="ok">Key stored</Badge>;
    case "unreadable":
      return <Badge tone="danger">Key unreadable: enter it again</Badge>;
    default:
      return <Badge>No key</Badge>;
  }
}

function Connection({ provider }: { provider: ProviderResponse }) {
  const store = useStore(provider.id);
  const [notice, setNotice] = useState<string>();
  const [removing, setRemoving] = useState(false);
  const schema = connectionSchema(provider);
  const form = useSubmit(
    schema,
    async (body) => {
      if (Object.keys(body).length === 0) return { saved: provider, dropped: false };
      const saved = await updateProvider(provider.id, body);
      return {
        saved,
        dropped: dropsKey(provider, body),
        droppedHeaders: dropsHeaders(provider, body),
        switched: body.api !== undefined,
      };
    },
    (result) => {
      store(result.saved);
      const notes = ["Saved."];
      if (result.dropped) {
        notes.push(
          "The key was removed because the address moved to another server: enter it again."
        );
      }
      if (result.droppedHeaders) {
        notes.push(
          "The custom headers were removed because the address moved to another server: enter them again."
        );
      }
      if (result.switched && result.saved.api) {
        notes.push(
          `Answers now use ${apiLabel(result.saved.api)}. Earlier answers go back to the model as their text.`
        );
      }
      setNotice(notes.join(" "));
    }
  );
  const enable = useMutation({
    mutationFn: (enabled: boolean) => updateProvider(provider.id, { enabled }),
    onSuccess: store,
  });
  const removeKey = useMutation({
    mutationFn: () => updateProvider(provider.id, { apiKey: "" }),
    onSuccess: (result) => {
      store(result);
      setRemoving(false);
      setNotice("The key was removed.");
    },
  });
  const detect = useMutation({
    mutationFn: () => detectProviderApi(provider.id),
    onMutate: () => setNotice(undefined),
    onSuccess: (result) => {
      store(result);
      const api = apiLabel(result.api ?? "chat_completions");
      setNotice(
        result.detected
          ? `Detected: answers use ${api}.`
          : `Copilot could not tell which API the server has, so answers use ${api}. Check the address, key, and headers, then detect again.`
      );
    },
  });
  const enabled = enable.isPending ? (enable.variables ?? provider.enabled) : provider.enabled;

  return (
    <Section
      title="Connection"
      description={
        <span className="flex flex-wrap items-center gap-2">
          {presetLabel(provider.kind, provider.preset)}
          {provider.api ? <Badge>{apiLabel(provider.api)}</Badge> : null}
          <KeyBadge provider={provider} />
        </span>
      }
    >
      <div className="space-y-6">
        <Switch
          label="Use this provider"
          hint="When it is off, its models leave the model picker."
          checked={enabled}
          disabled={enable.isPending}
          onChange={(event) => enable.mutate(event.target.checked)}
        />
        <FormAlert>{enable.error ? describeError(enable.error).message : null}</FormAlert>
        <form
          key={provider.updatedAt}
          noValidate
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            setNotice(undefined);
            const data = new FormData(event.currentTarget);
            void form.submit({
              name: text(data, "name"),
              baseUrl: text(data, "baseUrl"),
              apiKey: text(data, "apiKey"),
              api: text(data, "api") || undefined,
            });
          }}
        >
          <FormAlert>{form.alert}</FormAlert>
          <FormNotice>{notice}</FormNotice>
          <TextField
            label="Name"
            name="name"
            autoComplete="off"
            defaultValue={provider.name}
            error={form.errors.name}
          />
          <TextField
            label="Server address"
            name="baseUrl"
            type="url"
            inputMode="url"
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            defaultValue={provider.baseUrl}
            hint="Moving to another host removes the stored key and custom headers unless you enter new ones."
            error={form.errors.baseUrl}
          />
          <TextField
            label={provider.key === "missing" ? "API key" : "New API key"}
            name="apiKey"
            type="password"
            autoComplete="off"
            spellCheck={false}
            placeholder={provider.key === "set" ? "Leave empty to keep the stored key" : undefined}
            hint="Stored encrypted on your server. It is never shown again."
            error={form.errors.apiKey}
          />
          {choosesApi(provider) && provider.api ? (
            <details className="group/advanced rounded-md border border-line">
              <summary className="disclosure">
                <LuChevronRight
                  aria-hidden
                  className="size-4 shrink-0 text-muted transition-transform group-open/advanced:rotate-90"
                />
                Advanced
              </summary>
              <div className="space-y-4 border-t border-line p-4">
                <ApiPicker defaultValue={provider.api} />
                {detectsApi(provider) ? (
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <p className="text-sm text-muted">
                      Copilot asked the server which API it has when you added it.
                    </p>
                    <Button
                      variant="secondary"
                      busy={detect.isPending}
                      onClick={() => detect.mutate()}
                    >
                      Detect Again
                    </Button>
                  </div>
                ) : null}
                <FormAlert>{detect.error ? describeError(detect.error).message : null}</FormAlert>
              </div>
            </details>
          ) : null}
          <div className="flex flex-wrap justify-end gap-2">
            {provider.key === "missing" ? null : (
              <Button variant="secondary" onClick={() => setRemoving(true)}>
                Remove Key
              </Button>
            )}
            <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
              Save Connection
            </Button>
          </div>
        </form>
      </div>
      <ConfirmDialog
        open={removing}
        title="Remove the API key?"
        confirm="Remove Key"
        busy={removeKey.isPending}
        error={removeKey.error ? describeError(removeKey.error).message : undefined}
        onConfirm={() => removeKey.mutate()}
        onCancel={() => {
          setRemoving(false);
          removeKey.reset();
        }}
      >
        <p>Chats with this provider's models fail until you enter a key again.</p>
      </ConfirmDialog>
    </Section>
  );
}

function HeadersBadge({ provider }: { provider: ProviderResponse }) {
  switch (provider.headers) {
    case "set":
      return <Badge tone="ok">Stored</Badge>;
    case "unreadable":
      return <Badge tone="danger">Unreadable: enter them again</Badge>;
    default:
      return null;
  }
}

/**
 * The custom headers every request carries. Their values are never shown, so saving replaces
 * them all: the hint names the stored headers, and removing them is a separate action.
 */
function CustomHeaders({ provider }: { provider: ProviderResponse }) {
  const store = useStore(provider.id);
  const [rows, setRows] = useState<HeaderRow[]>([]);
  const [notice, setNotice] = useState<string>();
  const [removing, setRemoving] = useState(false);
  const [round, setRound] = useState(0);
  const stored = provider.headers !== "missing";
  const form = useSubmit(
    headersSchema,
    (body) => updateProvider(provider.id, body),
    (saved) => {
      store(saved);
      setRows([]);
      setRound((value) => value + 1);
      setNotice(stored ? "Headers replaced." : "Headers saved.");
    }
  );
  const remove = useMutation({
    mutationFn: () => updateProvider(provider.id, { headers: {} }),
    onSuccess: (saved) => {
      store(saved);
      setRemoving(false);
      setNotice("Headers removed.");
    },
  });
  const hint =
    provider.headerNames.length > 0
      ? `Stored: ${provider.headerNames.join(", ")}. Values are never shown, so saving replaces every stored header: enter all the headers this provider needs, including the ones you keep. Leave this empty to keep them.`
      : HEADERS_HINT;

  return (
    <Section
      title="Custom Headers"
      description={
        <span className="flex flex-wrap items-center gap-2">
          Extra headers sent with every request, stored encrypted.
          <HeadersBadge provider={provider} />
        </span>
      }
    >
      <form
        key={round}
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          setNotice(undefined);
          void form.submit({ rows });
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        <HeaderRows rows={rows} onChange={setRows} error={form.errors.headers} hint={hint} />
        <div className="flex flex-wrap justify-end gap-2">
          {stored ? (
            <Button variant="secondary" onClick={() => setRemoving(true)}>
              Remove Headers
            </Button>
          ) : null}
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            {stored ? "Replace Headers" : "Save Headers"}
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={removing}
        title="Remove the custom headers?"
        confirm="Remove Headers"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => {
          setRemoving(false);
          remove.reset();
        }}
      >
        <p>Every custom header is deleted. A server that needs them refuses this connection.</p>
      </ConfirmDialog>
    </Section>
  );
}

/**
 * The connection's default LiteLLM tags, which every answer of a chat that names none sends as
 * `x-litellm-tags`. Saving replaces them; an empty list sends none.
 */
function LitellmTags({ provider }: { provider: ProviderResponse }) {
  const store = useStore(provider.id);
  const [tags, setTags] = useState(provider.tags);
  const [notice, setNotice] = useState<string>();
  const save = useMutation({
    mutationFn: (next: string[]) => updateProvider(provider.id, { tags: next }),
    onMutate: () => setNotice(undefined),
    onSuccess: (saved) => {
      store(saved);
      setTags(saved.tags);
      setNotice(saved.tags.length > 0 ? "Tags saved." : "Tags removed.");
    },
  });
  const changed = tags.join(",") !== provider.tags.join(",");
  const error = save.error ? describeError(save.error) : null;

  return (
    <Section title="LiteLLM Tags" description={TAGS_HINT}>
      <form
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          save.mutate(tags);
        }}
      >
        <FormAlert>{error && error.field !== "tags" ? error.message : null}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        <TagEditor
          label="Default tags"
          value={tags}
          onChange={(next) => {
            setTags(next);
            setNotice(undefined);
          }}
          error={error?.field === "tags" ? error.message : undefined}
          hint="For example restricted or team:core. Enter or a comma adds a tag; a chat can use its own in Request settings."
        />
        <div className="flex justify-end">
          <Button type="submit" busy={save.isPending} disabled={!changed}>
            Save Tags
          </Button>
        </div>
      </form>
    </Section>
  );
}

function Models({ provider, state }: { provider: ProviderResponse; state: ConnectState | null }) {
  const stale = useStale();
  const models = useQuery({
    queryKey: keys.providerModels(provider.id),
    queryFn: ({ signal }) => fetchProviderModels(provider.id, signal),
  });
  const [notice, setNotice] = useState(state?.refresh ? refreshSummary(state.refresh) : undefined);
  const [query, setQuery] = useState("");
  const [show, setShow] = useState<Show>("all");
  const [limit, setLimit] = useState(MODELS_PAGE);
  const refresh = useMutation({
    mutationFn: () => refreshProvider(provider.id),
    onMutate: () => setNotice(undefined),
    onSuccess: (report) => {
      setNotice(refreshSummary(report));
      stale();
    },
  });
  const all = models.data ?? [];
  const shown = filterModels(all, query, show);
  const enabled = all.filter((model) => model.enabled).length;
  const problem = refresh.error
    ? describeError(refresh.error).message
    : refresh.isIdle
      ? state?.problem
      : undefined;

  return (
    <Section
      title="Models"
      description="Turn on the models you want in the model picker."
      actions={
        <Button variant="secondary" busy={refresh.isPending} onClick={() => refresh.mutate()}>
          {refresh.isPending ? null : <LuRefreshCw aria-hidden />}
          Test and Refresh
        </Button>
      }
    >
      <div className="space-y-4">
        <FormAlert>
          {problem
            ? `The connection test failed: ${problem} Fix the connection, then test again.`
            : null}
        </FormAlert>
        <FormNotice>{notice}</FormNotice>
        <QueryState query={models}>
          {all.length === 0 ? (
            <p className="text-sm text-muted">No models yet. Test the connection to list them.</p>
          ) : (
            <>
              <div className="flex flex-col gap-2 sm:flex-row">
                <div className="relative flex-1">
                  <label htmlFor="model-search" className="sr-only">
                    Search models
                  </label>
                  <LuSearch aria-hidden className="input-icon" />
                  <input
                    id="model-search"
                    type="search"
                    value={query}
                    placeholder="Search models"
                    autoComplete="off"
                    onChange={(event) => {
                      setQuery(event.target.value);
                      setLimit(MODELS_PAGE);
                    }}
                    className="field-input mt-0 pl-9"
                  />
                </div>
                <div className="sm:w-44">
                  <label htmlFor="model-show" className="sr-only">
                    Show
                  </label>
                  <select
                    id="model-show"
                    value={show}
                    onChange={(event) => {
                      setShow(event.target.value as Show);
                      setLimit(MODELS_PAGE);
                    }}
                    className="field-input mt-0"
                  >
                    <option value="all">All models</option>
                    <option value="enabled">Turned on</option>
                    <option value="disabled">Turned off</option>
                  </select>
                </div>
              </div>
              <p className="text-sm text-muted" aria-live="polite">
                {`${enabled} of ${all.length} turned on${shown.length === all.length ? "" : `, ${shown.length} shown`}`}
              </p>
              {shown.length === 0 ? (
                <p className="text-sm text-muted">No model matches.</p>
              ) : (
                <ul className="divide-y divide-line">
                  {shown.slice(0, limit).map((model) => (
                    <ModelRow key={model.id} model={model} />
                  ))}
                </ul>
              )}
              {shown.length > limit ? (
                <div className="flex justify-center">
                  <Button variant="secondary" onClick={() => setLimit(limit + MODELS_PAGE)}>
                    Show More ({shown.length - limit} left)
                  </Button>
                </div>
              ) : null}
            </>
          )}
        </QueryState>
      </div>
    </Section>
  );
}

function Remove({ provider, reload }: { provider: ProviderDetailsResponse; reload: () => void }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const remove = useMutation({
    mutationFn: () => deleteProvider(provider.id),
    onSuccess: () => {
      client.removeQueries({ queryKey: keys.provider(provider.id) });
      void client.invalidateQueries({ queryKey: keys.providers });
      void client.invalidateQueries({ queryKey: keys.models });
      navigate(path.providers, { replace: true });
    },
  });

  return (
    <Section title="Delete Provider" description="Removes the connection and all of its models.">
      <Button
        variant="danger"
        onClick={() => {
          reload();
          setOpen(true);
        }}
      >
        Delete Provider
      </Button>
      <ConfirmDialog
        open={open}
        title={`Delete ${provider.name}?`}
        confirm="Delete Provider"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => {
          setOpen(false);
          remove.reset();
        }}
      >
        <p>{usageText(provider.usage)}</p>
        <p>This cannot be undone.</p>
      </ConfirmDialog>
    </Section>
  );
}

/** Settings, Providers, one connection: its settings, its models, and delete. */
export function ProviderDetails({ id }: { id: string }) {
  const state = useLocation().state as ConnectState | null;
  const admin = isAdmin(useUser());
  const details = useQuery({
    queryKey: keys.provider(id),
    queryFn: ({ signal }) => fetchProvider(id, signal),
  });
  const provider = details.data;

  return (
    <SettingsPage title="Provider" heading={provider?.name} back={BACK}>
      <QueryState query={details} back={BACK}>
        {provider ? (
          <>
            <Connection provider={provider} />
            <CustomHeaders provider={provider} />
            <LitellmTags provider={provider} />
            <Models provider={provider} state={state} />
            {admin ? <ProviderAccess provider={provider} /> : null}
            <Remove provider={provider} reload={() => void details.refetch()} />
          </>
        ) : null}
      </QueryState>
    </SettingsPage>
  );
}
