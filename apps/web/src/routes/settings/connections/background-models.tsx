import type {
  BackgroundModels,
  BackgroundModelsResponse,
  ConnectionResponse,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchBackgroundModels, saveBackgroundModels } from "@web/api/routes/encryption";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { Select } from "@web/components/Form/Select";
import { TextField } from "@web/components/Form/TextField";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { text } from "@web/forms";
import { plural } from "@web/routes/settings/format";
import { useState } from "react";

/** How often the work that is left is asked for while there is some. */
const CHECK_MS = 5_000;

type Job = "search" | "scans";

/** What the form says. A prefix keeps its spaces, because the model sees them. */
export function toModels(form: FormData): BackgroundModels {
  const choice = (job: Job) => {
    const connectionId = text(form, `${job}Connection`);
    return connectionId ? { connectionId, model: text(form, `${job}Model`) } : null;
  };
  const prefix = (name: string) => String(form.get(name) ?? "");
  const search = choice("search");
  return {
    search: search && {
      ...search,
      queryPrefix: prefix("queryPrefix"),
      documentPrefix: prefix("documentPrefix"),
    },
    scans: choice("scans"),
  };
}

type ChoiceProps = {
  job: Job;
  label: string;
  hint: string;
  modelHint: string;
  connections: ConnectionResponse[];
  saved: { connectionId: string; model: string } | null;
  error?: string;
  onConnection: (connectionId: string) => void;
  connectionId: string;
};

/** The connection for `job` and its model. */
function Choice({ job, connections, saved, error, connectionId, ...props }: ChoiceProps) {
  const known = connections.find(({ provider }) => provider.key === connectionId);
  return (
    <div className="space-y-4">
      <Select
        label={props.label}
        hint={props.hint}
        name={`${job}Connection`}
        value={connectionId}
        onChange={(event) => props.onConnection(event.target.value)}
      >
        <option value="">Off</option>
        {connections.map(({ provider }) => (
          <option key={provider.key} value={provider.key}>
            {provider.name}
          </option>
        ))}
      </Select>
      {known ? (
        <TextField
          key={connectionId}
          label="Model"
          name={`${job}Model`}
          hint={props.modelHint}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          defaultValue={saved?.connectionId === connectionId ? saved.model : ""}
          error={error}
        />
      ) : null}
    </div>
  );
}

function progress({ models, files }: BackgroundModelsResponse): string | null {
  if (!models.search) return null;
  if (files === 0) return "Every document on this device is ready for the search.";
  return `${plural(files, "file")} left to prepare on this device.`;
}

export function BackgroundModelsForm({
  saved,
  connections,
}: {
  saved: BackgroundModelsResponse;
  connections: ConnectionResponse[];
}) {
  const client = useQueryClient();
  const { search, scans } = saved.models;
  const [searchId, setSearchId] = useState(search?.connectionId ?? "");
  const [scansId, setScansId] = useState(scans?.connectionId ?? "");
  const save = useMutation({
    mutationFn: saveBackgroundModels,
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.backgroundModels });
      // It names who gets the documents.
      void client.invalidateQueries({ queryKey: keys.capabilities });
    },
  });
  const problem = save.error ? describeError(save.error) : undefined;
  const at = (job: Job) => (problem?.field === job ? problem.message : undefined);
  const placed = at("search") ?? at("scans");
  const state = progress(saved);

  return (
    <form
      noValidate
      className="max-w-2xl space-y-6"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(toModels(new FormData(event.currentTarget)));
      }}
    >
      <FormAlert>{placed ? null : problem?.message}</FormAlert>
      <FormNotice>{save.isSuccess ? "Saved." : null}</FormNotice>
      <Choice
        job="search"
        label="Search by Meaning"
        hint="Gets the whole text of your documents, so that search also finds what is said in other words. Off, search finds words only."
        modelHint="The id of an embedding model, for example text-embedding-3-small."
        connections={connections}
        saved={search}
        error={at("search")}
        connectionId={searchId}
        onConnection={setSearchId}
      />
      {searchId ? (
        <details className="rounded-md border border-line bg-surface px-3 py-2 text-sm">
          <summary className="cursor-pointer font-medium">Prefixes for the Model</summary>
          <div className="mt-3 space-y-4 pb-1">
            <TextField
              label="Before a Question (Optional)"
              name="queryPrefix"
              autoComplete="off"
              spellCheck={false}
              hint="Only for models whose description asks for one."
              defaultValue={search?.queryPrefix ?? ""}
            />
            <TextField
              label="Before a Passage (Optional)"
              name="documentPrefix"
              autoComplete="off"
              spellCheck={false}
              hint="{title} becomes the name of the file."
              defaultValue={search?.documentPrefix ?? ""}
            />
          </div>
        </details>
      ) : null}
      {state ? <p className="text-sm text-muted">{state}</p> : null}
      {saved.error ? <p className="text-sm text-danger">{saved.error}</p> : null}
      <Choice
        job="scans"
        label="Scanned Pages"
        hint="Gets pictures of the pages without text and writes down what they say. Your devices share the result, so each page is paid for once."
        modelHint="The id of a model that sees pictures."
        connections={connections}
        saved={scans}
        error={at("scans")}
        connectionId={scansId}
        onConnection={setScansId}
      />
      <div className="flex justify-end">
        <Button type="submit" busy={save.isPending}>
          Save
        </Button>
      </div>
    </form>
  );
}

/** Settings, AI Connections: the models that work on documents besides the model of a chat. */
export function BackgroundModelsSection({ connections }: { connections: ConnectionResponse[] }) {
  const models = useQuery({
    queryKey: keys.backgroundModels,
    queryFn: ({ signal }) => fetchBackgroundModels(signal),
    refetchInterval: ({ state }) => (state.data && state.data.files > 0 ? CHECK_MS : false),
  });
  return (
    <Section
      title="Models for Documents"
      description="They work in the background while Read Documents is on in Features."
    >
      <QueryState query={models}>
        {models.data ? (
          <BackgroundModelsForm saved={models.data} connections={connections} />
        ) : null}
      </QueryState>
    </Section>
  );
}
