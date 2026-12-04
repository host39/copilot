import type {
  ModelResponse,
  ProviderAccessResponse,
  ProviderResponse,
  UserResponse,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchProviderModels } from "@web/api/routes/providers";
import { fetchProviderAccess, saveProviderAccess } from "@web/api/routes/sharing";
import { fetchEveryUser } from "@web/api/routes/users";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SharePicker } from "@web/components/Settings/SharePicker";
import {
  type Grants,
  providerAccessBody,
  type Share,
  setGrants,
  toGrants,
  toShare,
} from "@web/routes/settings/sharing";
import { useId, useState } from "react";

/** One user's models: how many are on, and a checkbox for each enabled model of the connection. */
function UserGrant({
  user,
  models,
  granted,
  onChange,
}: {
  user: UserResponse;
  models: ModelResponse[];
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

const UNSHARE =
  "Its models leave other users' chats, projects, and schedules, as if the connection were deleted for them. Your own use is not affected.";
const NARROW =
  "Users you do not grant models lose them in their chats, projects, and schedules, as if the models were turned off for them.";

/** The question before a save that takes access away: stopping to share, or fewer users. */
function Narrow({
  open,
  unsharing,
  name,
  busy,
  error,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  unsharing: boolean;
  name: string;
  busy: boolean;
  error: unknown;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <ConfirmDialog
      open={open}
      title={unsharing ? `Stop sharing ${name}?` : `Limit ${name} to selected users?`}
      confirm={unsharing ? "Stop Sharing" : "Limit Access"}
      busy={busy}
      error={error ? describeError(error).message : undefined}
      onConfirm={onConfirm}
      onCancel={onCancel}
    >
      <p>{unsharing ? UNSHARE : NARROW}</p>
    </ConfirmDialog>
  );
}

function AccessForm({
  provider,
  access,
  models,
}: {
  provider: ProviderResponse;
  access: ProviderAccessResponse;
  models: ModelResponse[];
}) {
  const client = useQueryClient();
  const [share, setShare] = useState<Share>(toShare(access.audience));
  const [grants, setGrantsState] = useState<Grants>(toGrants(access.grants));
  const [notice, setNotice] = useState<string>();
  const [confirming, setConfirming] = useState(false);
  const enabled = models.filter((model) => model.enabled);
  const users = useQuery({
    queryKey: keys.usersAll,
    queryFn: ({ signal }) => fetchEveryUser(signal),
    enabled: share === "selected",
  });
  const save = useMutation({
    mutationFn: () =>
      saveProviderAccess(
        provider.id,
        providerAccessBody(
          share,
          grants,
          models.map((model) => model.id)
        )
      ),
    onSuccess: (saved) => {
      client.setQueryData(keys.providerAccess(provider.id), saved);
      void client.invalidateQueries({ queryKey: keys.providers });
      void client.invalidateQueries({ queryKey: keys.models });
      void client.invalidateQueries({ queryKey: keys.sharedProviders });
      // What each user is granted changed with it.
      void client.invalidateQueries({ queryKey: keys.users });
      // The form keeps its place, so it takes over what the server stored.
      setShare(toShare(saved.audience));
      setGrantsState(toGrants(saved.grants));
      setConfirming(false);
      setNotice(
        saved.audience === null
          ? "The connection is private again."
          : "Access saved. Disabled models stay unavailable to everyone."
      );
    },
  });
  const unsharing = share === "private" && access.audience !== null;
  const narrowing = share === "selected" && access.audience === "everyone";
  const asking = unsharing || narrowing;
  const candidates = (users.data ?? []).filter((user) => !user.disabled);

  return (
    <div className="space-y-4">
      <FormAlert>
        {confirming ? null : save.error ? describeError(save.error).message : null}
      </FormAlert>
      <FormNotice>{notice}</FormNotice>
      <SharePicker
        value={share}
        onChange={(next) => {
          setShare(next);
          setNotice(undefined);
        }}
      />
      {share === "everyone" ? (
        <p className="text-sm text-muted">
          Every user can use every enabled model of this connection. Nobody sees its key, headers,
          address, or tags.
        </p>
      ) : null}
      {share === "selected" ? (
        <div className="space-y-2">
          <p className="text-sm text-muted">
            Choose which of the enabled models each user may use. Users without a model cannot see
            the connection.
          </p>
          {enabled.length === 0 ? (
            <p className="text-sm text-muted">
              No model is turned on yet. Turn on models above, then grant them here.
            </p>
          ) : (
            <QueryState query={users}>
              {candidates.length === 0 ? (
                <p className="text-sm text-muted">There are no other users yet.</p>
              ) : (
                <ul className="list-panel">
                  {candidates.map((user) => (
                    <UserGrant
                      key={user.id}
                      user={user}
                      models={enabled}
                      granted={grants[user.id] ?? []}
                      onChange={(modelIds) => {
                        setGrantsState((current) => setGrants(current, user.id, modelIds));
                        setNotice(undefined);
                      }}
                    />
                  ))}
                </ul>
              )}
            </QueryState>
          )}
        </div>
      ) : null}
      <div className="flex justify-end">
        <Button
          busy={save.isPending && !asking}
          onClick={() => {
            setNotice(undefined);
            if (asking) setConfirming(true);
            else save.mutate();
          }}
        >
          Save Access
        </Button>
      </div>
      <Narrow
        open={confirming}
        unsharing={unsharing}
        name={provider.name}
        busy={save.isPending}
        error={save.error}
        onConfirm={() => save.mutate()}
        onCancel={() => {
          setConfirming(false);
          save.reset();
        }}
      />
    </div>
  );
}

/**
 * Who may use the connection (administrators): private, everyone, or selected users with the
 * models each may use. Any administrator manages a shared connection, not only its creator.
 */
export function ProviderAccess({ provider }: { provider: ProviderResponse }) {
  const access = useQuery({
    queryKey: keys.providerAccess(provider.id),
    queryFn: ({ signal }) => fetchProviderAccess(provider.id, signal),
  });
  const models = useQuery({
    queryKey: keys.providerModels(provider.id),
    queryFn: ({ signal }) => fetchProviderModels(provider.id, signal),
  });
  const shared = access.data ? access.data.audience !== null : provider.shared !== null;

  return (
    <Section
      title="Access"
      description={
        <span className="flex flex-wrap items-center gap-2">
          Share this connection with other users, who never see its key or address.
          {shared ? <Badge tone="accent">Shared</Badge> : null}
        </span>
      }
    >
      <QueryState query={access}>
        {access.data ? (
          <QueryState query={models}>
            <AccessForm
              key={provider.id}
              provider={provider}
              access={access.data}
              models={models.data ?? []}
            />
          </QueryState>
        ) : null}
      </QueryState>
    </Section>
  );
}
