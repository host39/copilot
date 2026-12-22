import type { SessionResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchSessions, revokeOtherSessions, revokeSession } from "@web/api/routes/auth";
import { keys } from "@web/api/routes/keys";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useConfirmSignOut } from "@web/hooks/useConfirmSignOut";
import { deviceName, sortSessions } from "@web/routes/settings/devices/devices";
import { ago, dateTime } from "@web/routes/settings/format";
import { useState } from "react";
import { LuLaptop, LuSmartphone } from "react-icons/lu";

function Device({
  session,
  busy,
  onSignOut,
}: {
  session: SessionResponse;
  busy: boolean;
  onSignOut: () => void;
}) {
  const name = deviceName(session.userAgent);
  const Icon = /Android|iOS/.test(name) ? LuSmartphone : LuLaptop;
  return (
    <li className="flex flex-wrap items-center gap-3 py-3">
      <Icon aria-hidden className="size-5 shrink-0 text-muted" />
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
          <span className="break-words">{name}</span>
          {session.current ? <Badge tone="accent">This Device</Badge> : null}
        </p>
        <p className="text-sm text-muted">
          {session.current ? "Active Now" : `Last used ${ago(session.lastUsedAt)}`}
          {session.ip ? ` · ${session.ip}` : ""}
          {` · Signed in ${dateTime(session.createdAt)}`}
        </p>
      </div>
      <Button
        variant="secondary"
        busy={busy}
        onClick={onSignOut}
        aria-label={`Sign out ${session.current ? "this device" : name}`}
      >
        Sign Out
      </Button>
    </li>
  );
}

/** Settings, Devices: where the account is signed in. */
export default function DevicesPage() {
  const client = useQueryClient();
  const { signOut, dialog } = useConfirmSignOut();
  const sessions = useQuery({
    queryKey: keys.sessions,
    queryFn: ({ signal }) => fetchSessions(signal),
  });
  const [notice, setNotice] = useState<string>();
  const revoke = useMutation({
    mutationFn: revokeSession,
    onSuccess: () => {
      setNotice("Signed out.");
      return client.invalidateQueries({ queryKey: keys.sessions });
    },
  });
  const others = useMutation({
    mutationFn: revokeOtherSessions,
    onSuccess: () => {
      setNotice("Every other device was signed out.");
      return client.invalidateQueries({ queryKey: keys.sessions });
    },
  });
  const list = sortSessions(sessions.data ?? []);
  const failure = revoke.error ?? others.error;

  return (
    <SettingsPage
      title="Devices"
      description="Where your account is signed in. Signing a device out ends its session at once."
      actions={
        list.some((session) => !session.current) ? (
          <Button
            variant="secondary"
            busy={others.isPending}
            onClick={() => {
              setNotice(undefined);
              others.mutate();
            }}
          >
            Sign Out Other Devices
          </Button>
        ) : null
      }
    >
      <QueryState query={sessions}>
        <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        <ul className="divide-y divide-line">
          {list.map((session) => (
            <Device
              key={session.id}
              session={session}
              busy={revoke.isPending && revoke.variables === session.id}
              onSignOut={() => {
                setNotice(undefined);
                if (session.current) signOut();
                else revoke.mutate(session.id);
              }}
            />
          ))}
        </ul>
        {dialog}
      </QueryState>
    </SettingsPage>
  );
}
