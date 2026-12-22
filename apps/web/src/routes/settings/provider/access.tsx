import type {
  ProviderAccessResponse,
  ProviderModel,
  ProviderResponse,
  UserResponse,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchProviderAccess, saveProviderAccess } from "@web/api/routes/sharing";
import { fetchEveryUser } from "@web/api/routes/users";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { type Grants, providerAccessBody, setGrants, toGrants } from "@web/routes/settings/sharing";
import { useId, useState } from "react";

/** One user's models: how many are on, and a checkbox for each model of the connection. */
function UserGrant({
  user,
  models,
  granted,
  onChange,
}: {
  user: UserResponse;
  models: ProviderModel[];
  granted: string[];
  onChange: (modelIds: string[]) => void;
}) {
  const id = useId();
  const count = models.filter((model) => granted.includes(model.id)).length;
  return (
    <li>
      <details className="group/user">
        <summary className="disclosure min-h-11 justify-between">
          <span className="min-w-0 truncate">
            {user.displayName} <span className="text-muted">{`@${user.username}`}</span>
          </span>
          <Badge
            tone={count > 0 ? "accent" : "neutral"}
          >{`${count} of ${models.length} models`}</Badge>
        </summary>
        <div className="space-y-1 border-t border-line px-3 py-2">
          <div className="flex gap-2 pb-1">
            <Button variant="secondary" onClick={() => onChange(models.map((model) => model.id))}>
              All Models
            </Button>
            <Button variant="secondary" onClick={() => onChange([])}>
              No Models
            </Button>
          </div>
          <ul>
            {models.map((model) => (
              <li key={model.id}>
                <label
                  htmlFor={`${id}-${model.id}`}
                  className="flex min-h-9 cursor-pointer items-center gap-3 text-sm"
                >
                  <input
                    id={`${id}-${model.id}`}
                    type="checkbox"
                    checked={granted.includes(model.id)}
                    onChange={(event) =>
                      onChange(
                        event.target.checked
                          ? [...granted, model.id]
                          : granted.filter((item) => item !== model.id)
                      )
                    }
                  />
                  <span className="min-w-0 break-words">{model.displayName}</span>
                </label>
              </li>
            ))}
          </ul>
        </div>
      </details>
    </li>
  );
}

function AccessForm({
  provider,
  access,
}: {
  provider: ProviderResponse;
  access: ProviderAccessResponse;
}) {
  const client = useQueryClient();
  const [grants, setGrantsState] = useState<Grants>(toGrants(access.grants));
  const [notice, setNotice] = useState<string>();
  const users = useQuery({
    queryKey: keys.usersAll,
    queryFn: ({ signal }) => fetchEveryUser(signal),
  });
  const save = useMutation({
    mutationFn: () =>
      saveProviderAccess(
        provider.id,
        providerAccessBody(
          grants,
          provider.models.map((model) => model.id)
        )
      ),
    onSuccess: (saved) => {
      client.setQueryData(keys.providerAccess(provider.id), saved);
      void client.invalidateQueries({ queryKey: keys.models });
      // What each user is granted changed with it.
      void client.invalidateQueries({ queryKey: keys.users });
      // The form keeps its place, so it takes over what the server stored.
      setGrantsState(toGrants(saved.grants));
      setNotice("Access saved.");
    },
  });
  const candidates = (users.data ?? []).filter((user) => !user.disabled);

  return (
    <div className="space-y-4">
      <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      <p className="text-sm text-muted">
        Choose which models each user may use, yourself included. Users without a model cannot see
        the connection.
      </p>
      <QueryState query={users}>
        <ul className="list-panel">
          {candidates.map((user) => (
            <UserGrant
              key={user.id}
              user={user}
              models={provider.models}
              granted={grants[user.id] ?? []}
              onChange={(modelIds) => {
                setGrantsState((current) => setGrants(current, user.id, modelIds));
                setNotice(undefined);
              }}
            />
          ))}
        </ul>
      </QueryState>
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
  );
}

/**
 * Who may use the connection (administrators). The providers file says whether that is everyone
 * or selected users; here administrators choose the models each selected user gets.
 */
export function ProviderAccess({ provider }: { provider: ProviderResponse }) {
  const selected = provider.audience === "selected";
  const access = useQuery({
    queryKey: keys.providerAccess(provider.id),
    queryFn: ({ signal }) => fetchProviderAccess(provider.id, signal),
    enabled: selected,
  });

  return (
    <Section title="Access">
      {!selected ? (
        <p className="text-sm text-muted">Every user can use every model of this connection.</p>
      ) : provider.models.length === 0 ? (
        <p className="text-sm text-muted">Grant its models here once the server has read them.</p>
      ) : (
        <QueryState query={access}>
          {access.data ? (
            <AccessForm key={provider.id} provider={provider} access={access.data} />
          ) : null}
        </QueryState>
      )}
    </Section>
  );
}
