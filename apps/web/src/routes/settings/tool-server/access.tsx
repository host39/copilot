import type {
  CredentialMode,
  ToolServerAccessResponse,
  ToolServerResponse,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchToolServerAccess, saveToolServerAccess } from "@web/api/routes/sharing";
import { fetchEveryUser } from "@web/api/routes/users";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SharePicker } from "@web/components/Settings/SharePicker";
import { type Share, toolServerAccessBody, toShare } from "@web/routes/settings/sharing";
import { useId, useState } from "react";

const CREDENTIALS: { value: CredentialMode; label: string; hint: string }[] = [
  {
    value: "per_user",
    label: "Each User Enters Their Own",
    hint: "Every user stores their own token or headers. Saving removes the ones stored on this server.",
  },
  {
    value: "shared",
    label: "Use These Credentials for Everyone",
    hint: "Everyone's requests carry the token and headers stored on this server. Users never see them.",
  },
];

/** Where a shared server's token and headers come from (only token or header servers have them). */
function CredentialChoice({
  value,
  onChange,
}: {
  value: CredentialMode;
  onChange: (value: CredentialMode) => void;
}) {
  const name = useId();
  return (
    <fieldset>
      <legend className="field-label">Credentials</legend>
      <div className="mt-2 grid gap-2 sm:grid-cols-2">
        {CREDENTIALS.map((option) => (
          <label key={option.value} className="choice-card choice-option">
            <input
              type="radio"
              name={name}
              value={option.value}
              checked={value === option.value}
              onChange={() => onChange(option.value)}
              className="sr-only"
            />
            <span className="font-medium">{option.label}</span>
            <span className="text-muted">{option.hint}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

const UNSHARE =
  "Other users' assistants, agents, and threads lose the server, and every user's own credentials and sign-ins for it are deleted.";
const NARROW =
  "Users you do not select lose the server in their assistants, agents, and threads, and their own credentials and sign-ins for it are deleted.";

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
  server,
  access,
}: {
  server: ToolServerResponse;
  access: ToolServerAccessResponse;
}) {
  const client = useQueryClient();
  const id = useId();
  const [share, setShare] = useState<Share>(toShare(access.audience));
  const [credentials, setCredentials] = useState<CredentialMode>(access.credentials);
  const [userIds, setUserIds] = useState<string[]>(access.userIds);
  const [notice, setNotice] = useState<string>();
  const [confirming, setConfirming] = useState(false);
  const users = useQuery({
    queryKey: keys.usersAll,
    queryFn: ({ signal }) => fetchEveryUser(signal),
    enabled: share === "selected",
  });
  const save = useMutation({
    mutationFn: () =>
      saveToolServerAccess(server.id, toolServerAccessBody(share, credentials, userIds)),
    onSuccess: (saved) => {
      client.setQueryData(keys.toolServerAccess(server.id), saved);
      void client.invalidateQueries({ queryKey: keys.toolServers });
      void client.invalidateQueries({ queryKey: keys.sharedToolServers });
      // What each user is granted changed with it.
      void client.invalidateQueries({ queryKey: keys.users });
      // The form keeps its place, so it takes over what the server stored.
      setShare(toShare(saved.audience));
      setCredentials(saved.credentials);
      setUserIds(saved.userIds);
      setConfirming(false);
      setNotice(saved.audience === null ? "The tool server is private again." : "Access saved.");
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
      {share !== "private" && server.transport !== "stdio" && server.authMode === "headers" ? (
        <CredentialChoice
          value={credentials}
          onChange={(next) => {
            setCredentials(next);
            setNotice(undefined);
          }}
        />
      ) : null}
      {share !== "private" && server.authMode === "oauth" ? (
        <p role="note" className="text-sm text-muted">
          Every user signs in with their own account, so answers respect what that user may see.
          Your own sign-in never serves other users, and sharing ends it.
        </p>
      ) : null}
      {share === "selected" ? (
        <div className="space-y-2">
          <QueryState query={users}>
            {candidates.length === 0 ? (
              <p className="text-sm text-muted">There are no other users yet.</p>
            ) : (
              <fieldset>
                <legend className="field-label">Users</legend>
                <ul className="list-panel mt-2">
                  {candidates.map((user) => (
                    <li key={user.id}>
                      <label
                        htmlFor={`${id}-${user.id}`}
                        className="flex min-h-11 cursor-pointer items-center gap-3 px-3.5 text-sm"
                      >
                        <input
                          id={`${id}-${user.id}`}
                          type="checkbox"
                          checked={userIds.includes(user.id)}
                          onChange={(event) => {
                            setUserIds((current) =>
                              event.target.checked
                                ? [...current, user.id]
                                : current.filter((item) => item !== user.id)
                            );
                            setNotice(undefined);
                          }}
                        />
                        <span className="min-w-0 truncate">
                          {user.displayName}{" "}
                          <span className="text-muted">{`@${user.username}`}</span>
                        </span>
                      </label>
                    </li>
                  ))}
                </ul>
              </fieldset>
            )}
          </QueryState>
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
        name={server.name}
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

/** Who may use the tool server (administrators), and where its token and headers come from. */
export function ToolServerAccess({ server }: { server: ToolServerResponse }) {
  const access = useQuery({
    queryKey: keys.toolServerAccess(server.id),
    queryFn: ({ signal }) => fetchToolServerAccess(server.id, signal),
  });
  const shared = access.data ? access.data.audience !== null : server.shared !== null;

  return (
    <Section
      title="Access"
      description={
        <span className="flex flex-wrap items-center gap-2">
          Share this tool server with other users, who never see its address or credentials.
          {shared ? <Badge tone="accent">Shared</Badge> : null}
        </span>
      }
    >
      <QueryState query={access}>
        {access.data ? <AccessForm key={server.id} server={server} access={access.data} /> : null}
      </QueryState>
    </Section>
  );
}
