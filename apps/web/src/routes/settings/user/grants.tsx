import type {
  ProviderResponse,
  ToolServerResponse,
  UserAccessResponse,
  UserResponse,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchProviders } from "@web/api/routes/providers";
import { fetchUserAccess, saveUserAccess } from "@web/api/routes/sharing";
import { fetchToolServers } from "@web/api/routes/tool-servers";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { Switch } from "@web/components/Form/Switch";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { switchState, userAccessBody } from "@web/routes/settings/sharing";
import { useState } from "react";

const EVERYONE = "Shared with everyone";

/** A connection's models, one switch each (locked on when everyone may use it). */
function ConnectionSwitches({
  provider,
  on,
  onChange,
}: {
  provider: ProviderResponse;
  on: ReadonlySet<string>;
  onChange: (id: string, on: boolean) => void;
}) {
  const { audience, models } = provider;
  return (
    <div className="space-y-2">
      <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
        <span className="break-words">{provider.name}</span>
        {audience === "everyone" ? <Badge tone="accent">Everyone</Badge> : null}
      </p>
      {models.length === 0 ? (
        <p className="text-sm text-muted">It has no models yet.</p>
      ) : (
        <ul className="switch-list">
          {models.map((model) => {
            const state = switchState(audience, on.has(model.id));
            return (
              <li key={model.id} className="py-2.5">
                <Switch
                  label={model.displayName}
                  hint={state.locked ? "Open to everyone" : undefined}
                  checked={state.on}
                  disabled={state.locked}
                  onChange={(event) => onChange(model.id, event.target.checked)}
                />
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function GrantsForm({
  user,
  access,
  providers,
  servers,
}: {
  user: UserResponse;
  access: UserAccessResponse;
  providers: ProviderResponse[];
  servers: ToolServerResponse[];
}) {
  const client = useQueryClient();
  const [on, setOn] = useState<ReadonlySet<string>>(
    new Set([...access.modelIds, ...access.toolServerIds])
  );
  const [notice, setNotice] = useState<string>();
  const flip = (id: string, value: boolean) => {
    setOn((current) => {
      const next = new Set(current);
      if (value) next.add(id);
      else next.delete(id);
      return next;
    });
    setNotice(undefined);
  };
  // Only what is limited to selected users takes grants.
  const knownModels = providers
    .filter((provider) => provider.audience === "selected")
    .flatMap((provider) => provider.models.map((model) => model.id));
  const knownServers = servers
    .filter((server) => server.shared?.audience === "selected")
    .map((server) => server.id);
  const save = useMutation({
    mutationFn: () => saveUserAccess(user.id, userAccessBody(on, knownModels, knownServers)),
    onSuccess: (saved) => {
      client.setQueryData(keys.userAccess(user.id), saved);
      // The connections' and tool servers' own Access sections list who may use them.
      void client.invalidateQueries({ queryKey: keys.providers });
      void client.invalidateQueries({ queryKey: keys.toolServers });
      // The form keeps its place, so it takes over what the server stored.
      setOn(new Set([...saved.modelIds, ...saved.toolServerIds]));
      void client.invalidateQueries({ queryKey: keys.models });
      void client.invalidateQueries({ queryKey: keys.sharedToolServers });
      setNotice(`Access saved for ${user.displayName}.`);
    },
  });

  return (
    <>
      <Section
        title="Model Access"
        description="The models this user may use. A connection limited to selected users is granted model by model; one open to everyone is always on."
      >
        {providers.length === 0 ? (
          <p className="text-sm text-muted">The server has no AI connections yet.</p>
        ) : (
          <div className="space-y-5">
            {providers.map((provider) => (
              <ConnectionSwitches key={provider.id} provider={provider} on={on} onChange={flip} />
            ))}
          </div>
        )}
      </Section>
      <Section
        title="Tool Server Access"
        description="The shared tool servers this user may use. A server shared with everyone is always on."
      >
        {servers.length === 0 ? (
          <p className="text-sm text-muted">No tool server is shared yet. Share one on its page.</p>
        ) : (
          <ul className="switch-list">
            {servers.map((server) => {
              const state = switchState(server.shared?.audience ?? "selected", on.has(server.id));
              return (
                <li key={server.id} className="py-2.5">
                  <Switch
                    label={server.name}
                    hint={state.locked ? EVERYONE : undefined}
                    checked={state.on}
                    disabled={state.locked}
                    onChange={(event) => flip(server.id, event.target.checked)}
                  />
                </li>
              );
            })}
          </ul>
        )}
      </Section>
      {providers.length === 0 && servers.length === 0 ? null : (
        <div className="space-y-4">
          <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
          <FormNotice>{notice}</FormNotice>
          <div className="flex justify-end">
            <Button
              busy={save.isPending}
              onClick={() => {
                setNotice(undefined);
                save.mutate();
              }}
            >
              Save Access
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

/**
 * Model and tool server access of one user (administrators): a switch per model of every
 * connection and per shared tool server, saved together and replacing the user's grants.
 */
export function UserGrants({ user }: { user: UserResponse }) {
  const providers = useQuery({
    queryKey: keys.providers,
    queryFn: ({ signal }) => fetchProviders(signal),
  });
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const access = useQuery({
    queryKey: keys.userAccess(user.id),
    queryFn: ({ signal }) => fetchUserAccess(user.id, signal),
  });
  const sharedServers = (servers.data ?? []).filter((server) => server.shared !== null);
  // One state for everything the switches need: the first failure, else loading, else ready.
  const all = [providers, servers, access];
  const failed = all.find((query) => query.isError);
  const query = {
    isPending: failed === undefined && all.some((item) => item.isPending),
    isError: failed !== undefined,
    error: failed?.error ?? null,
    refetch: () => failed?.refetch(),
  };

  return (
    <QueryState query={query}>
      {access.data ? (
        <GrantsForm
          key={user.id}
          user={user}
          access={access.data}
          providers={providers.data ?? []}
          servers={sharedServers}
        />
      ) : null}
    </QueryState>
  );
}
