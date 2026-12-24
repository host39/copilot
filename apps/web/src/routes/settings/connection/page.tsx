import {
  type ConnectionResponse,
  type Preset,
  type ProviderApi,
  type ProviderKind,
  type ProviderResponse,
  presetSchema,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { deleteConnection, fetchConnections, saveConnection } from "@web/api/routes/encryption";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextArea } from "@web/components/Form/TextArea";
import { TextField } from "@web/components/Form/TextField";
import { emptyRow, HeaderRows } from "@web/components/Settings/HeaderRows";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { text } from "@web/forms";
import path from "@web/routes/path";
import { hasAddress, toRequest } from "@web/routes/settings/connection/form";
import { presetLabel } from "@web/routes/settings/providers/labels";
import { useState } from "react";
import { useNavigate, useParams } from "react-router-dom";

const BACK = { to: path.connections, label: "AI Connections" };

type FieldsProps = { provider?: ProviderResponse; preset: Preset };

/** Which service it is, and what an unknown one speaks. */
function ServerFields({
  provider,
  preset,
  kind,
  onPreset,
  onKind,
}: FieldsProps & {
  kind: ProviderKind;
  onPreset: (preset: Preset) => void;
  onKind: (kind: ProviderKind) => void;
}) {
  return (
    <>
      <Select
        label="Provider"
        value={preset}
        onChange={(event) => onPreset(presetSchema.parse(event.target.value))}
      >
        {presetSchema.options.map((option) => (
          <option key={option} value={option}>
            {option === "custom" ? "Other Server" : presetLabel(kind, option)}
          </option>
        ))}
      </Select>
      {preset === "custom" ? (
        <Select
          label="Speaks the API Of"
          value={kind}
          onChange={(event) => onKind(event.target.value === "anthropic" ? "anthropic" : "openai")}
        >
          <option value="openai">OpenAI</option>
          <option value="anthropic">Anthropic</option>
        </Select>
      ) : null}
      {preset === "custom" && kind === "openai" ? (
        <Select label="API" name="api" defaultValue={provider?.api ?? "chat_completions"}>
          <option value="chat_completions">Chat Completions</option>
          <option value="responses">Responses</option>
        </Select>
      ) : null}
    </>
  );
}

/** Where it is and the key for it. */
function AccessFields({ provider, preset, error }: FieldsProps & { error?: string }) {
  return (
    <>
      {hasAddress(preset) ? (
        <TextField
          key={preset}
          label="Address"
          name="baseUrl"
          type="url"
          inputMode="url"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder={
            preset === "ollama" ? "http://localhost:11434/v1" : "https://llm.example.com/v1"
          }
          hint="Each of your devices has to reach it."
          defaultValue={provider?.preset === preset ? provider.baseUrl : ""}
          error={error}
        />
      ) : null}
      <TextField
        label={hasAddress(preset) ? "API Key (Optional)" : "API Key"}
        name="apiKey"
        type="password"
        autoComplete="off"
        spellCheck={false}
        hint={
          provider?.hasApiKey
            ? "Leave it empty to keep the stored key."
            : "Encrypted before it leaves this device. It is never shown again."
        }
      />
      {provider?.hasApiKey ? (
        <label className="flex items-center gap-2.5 text-sm">
          <input type="checkbox" name="withoutKey" className="size-4" />
          Remove the Stored Key
        </label>
      ) : null}
    </>
  );
}

function ConnectionForm({ saved }: { saved?: ConnectionResponse }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const provider = saved?.provider;
  const [preset, setPreset] = useState<Preset>(provider?.preset ?? "openai");
  const [kind, setKind] = useState<ProviderKind>(provider?.kind ?? "openai");
  const [rows, setRows] = useState(
    () => provider?.headerNames.map((name) => ({ ...emptyRow(), name })) ?? []
  );
  const [asking, setAsking] = useState(false);

  const done = () => {
    // The first connection brings the first models.
    void client.invalidateQueries({ queryKey: keys.connections });
    void client.invalidateQueries({ queryKey: keys.models });
    navigate(path.connections);
  };
  const save = useMutation({
    mutationFn: (body: ReturnType<typeof toRequest>) => saveConnection(body, provider?.key),
    onSuccess: done,
  });
  const remove = useMutation({
    mutationFn: async () => {
      if (provider) await deleteConnection(provider.key);
    },
    onSuccess: done,
  });
  const problem = save.error ? describeError(save.error) : undefined;
  const at = (field: string) => (problem?.field === field ? problem.message : undefined);
  const placed = problem?.field && ["name", "baseUrl", "headers"].includes(problem.field);

  return (
    <form
      noValidate
      className="max-w-2xl space-y-6"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const form = {
          name: text(data, "name") || presetLabel(kind, preset),
          preset,
          kind,
          api: (text(data, "api") || "chat_completions") as ProviderApi,
          baseUrl: text(data, "baseUrl"),
          apiKey: text(data, "apiKey"),
          withoutKey: data.get("withoutKey") === "on",
          rows,
          models: text(data, "models"),
        };
        save.mutate(toRequest(form, saved));
      }}
    >
      <FormAlert>{placed ? null : (problem?.message ?? provider?.status?.error)}</FormAlert>
      <ServerFields
        provider={provider}
        preset={preset}
        kind={kind}
        onPreset={setPreset}
        onKind={setKind}
      />
      <TextField
        label="Name (Optional)"
        name="name"
        autoComplete="off"
        defaultValue={provider?.name ?? ""}
        error={at("name")}
      />
      <AccessFields provider={provider} preset={preset} error={at("baseUrl")} />
      <HeaderRows
        rows={rows}
        onChange={setRows}
        error={at("headers")}
        hint={
          provider?.headerNames.length
            ? "Sent with every request to this provider. Leave a value empty to keep the stored one."
            : "Sent with every request to this provider."
        }
      />
      <TextArea
        label="Models (Optional)"
        name="models"
        rows={3}
        spellCheck={false}
        autoCapitalize="none"
        hint="One model id per line. Leave it empty to offer every model of the provider."
        defaultValue={saved?.models.join("\n") ?? ""}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {provider ? (
          <Button variant="danger" className="mr-auto" onClick={() => setAsking(true)}>
            Delete
          </Button>
        ) : null}
        <Button type="submit" busy={save.isPending}>
          {provider ? "Save" : "Add Connection"}
        </Button>
      </div>
      <ConfirmDialog
        open={asking}
        title={`Delete ${provider?.name ?? ""}?`}
        confirm="Delete Connection"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => setAsking(false)}
      >
        <p>Threads that use its models stay, and need another model to go on.</p>
      </ConfirmDialog>
    </form>
  );
}

/** Settings, AI Connections, one of them or a new one. */
export default function ConnectionPage() {
  const { connectionId } = useParams();
  const connections = useQuery({
    queryKey: keys.connections,
    queryFn: ({ signal }) => fetchConnections(signal),
  });
  if (!connectionId) {
    return (
      <SettingsPage
        title="Add Connection"
        back={BACK}
        description="Copilot asks the provider for its models as soon as you add it."
      >
        <ConnectionForm />
      </SettingsPage>
    );
  }
  const saved = connections.data?.find(({ provider }) => provider.key === connectionId);
  return (
    <SettingsPage title="AI Connection" heading={saved?.provider.name} back={BACK}>
      <QueryState query={connections}>
        {saved ? (
          <ConnectionForm key={connectionId} saved={saved} />
        ) : (
          <p className="text-sm text-muted">This connection does not exist anymore.</p>
        )}
      </QueryState>
    </SettingsPage>
  );
}
