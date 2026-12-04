import type { SharedTool, SharedToolServerResponse, ToolMode } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import {
  clearOwnCredentials,
  confirmOwnSignIn,
  fetchSharedToolServer,
  fetchSharedToolServers,
  setOwnCredentials,
  signOutOwn,
  startOwnSignIn,
} from "@web/api/routes/sharing";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextField } from "@web/components/Form/TextField";
import { HeaderRows } from "@web/components/Settings/HeaderRows";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import path, { link } from "@web/routes/path";
import { plural } from "@web/routes/settings/format";
import type { HeaderRow } from "@web/routes/settings/headers";
import { credentialsSchema } from "@web/routes/settings/tool-server/forms";
import { needsSetup, sharedMark, signInBadge } from "@web/routes/settings/tool-server/sign-in";
import { SignInPanel } from "@web/routes/settings/tool-server/sign-in-panel";
import { useState } from "react";
import { LuChevronRight } from "react-icons/lu";
import { Link } from "react-router-dom";

const BACK = { to: path.toolServers, label: "Tool servers" };

const MODE_LABEL: Record<ToolMode, string> = { off: "Off", ask: "Ask", auto: "Auto" };

/** Shows a saved shared server at once, then refreshes the lists. */
function useStore() {
  const client = useQueryClient();
  return (saved: SharedToolServerResponse) => {
    client.setQueryData(keys.sharedToolServer(saved.id), saved);
    void client.invalidateQueries({ queryKey: keys.sharedToolServers });
  };
}

/** What the caller still has to do for a shared server, as a short badge label. */
function setupLabel(server: SharedToolServerResponse): string {
  return server.authMode === "oauth"
    ? signInBadge(server.signIn ?? "needs_sign_in").label
    : "Needs your credentials";
}

/** One tool, read-only: its title, description, and the mode the administrator chose. */
function ToolRow({ tool }: { tool: SharedTool }) {
  return (
    <li className="flex items-start gap-3 py-3">
      <div className="min-w-0 flex-1">
        <p className="break-words text-sm font-medium">{tool.title ?? tool.name}</p>
        {tool.description ? (
          <p className="mt-1 line-clamp-3 text-sm text-muted">{tool.description}</p>
        ) : null}
      </div>
      <Badge tone={tool.mode === "off" ? "neutral" : tool.mode === "auto" ? "accent" : "ok"}>
        {MODE_LABEL[tool.mode]}
      </Badge>
    </li>
  );
}

/** The user's own token and headers for a server that asks each user for theirs. */
function OwnCredentials({ server }: { server: SharedToolServerResponse }) {
  const store = useStore();
  const client = useQueryClient();
  const [rows, setRows] = useState<HeaderRow[]>([]);
  const [notice, setNotice] = useState<string>();
  const [removing, setRemoving] = useState(false);
  const [round, setRound] = useState(0);
  const stored = server.ownCredentials === "set" || server.ownCredentials === "unreadable";
  const form = useSubmit(
    credentialsSchema,
    (body) => setOwnCredentials(server.id, body),
    (saved) => {
      store(saved);
      setRows([]);
      setRound((value) => value + 1);
      setNotice(stored ? "Your credentials were replaced." : "Your credentials were saved.");
    }
  );
  const remove = useMutation({
    mutationFn: () => clearOwnCredentials(server.id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.sharedToolServers });
      setRemoving(false);
      setNotice("Your credentials were removed.");
    },
  });

  return (
    <>
      <form
        key={round}
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          setNotice(undefined);
          void form.submit({ bearer: text(new FormData(event.currentTarget), "bearer"), rows });
        }}
      >
        <p className="flex flex-wrap items-center gap-2 text-sm text-muted">
          Your own bearer token and headers for this server, stored encrypted. Nobody else can read
          them, administrators included.
          {server.ownCredentials === "set" ? <Badge tone="ok">Stored</Badge> : null}
          {server.ownCredentials === "unreadable" ? (
            <Badge tone="danger">Unreadable: enter them again</Badge>
          ) : null}
          {server.ownCredentials === "missing" ? <Badge tone="warn">None yet</Badge> : null}
        </p>
        <FormAlert>{form.alert}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        <TextField
          label="Bearer token"
          name="bearer"
          type="password"
          autoComplete="off"
          spellCheck={false}
          hint="Saving replaces your stored token and headers together."
          error={form.errors.bearer}
        />
        <HeaderRows rows={rows} onChange={setRows} error={form.errors.headers} />
        <div className="flex flex-wrap justify-end gap-2">
          {stored ? (
            <Button variant="secondary" onClick={() => setRemoving(true)}>
              Remove My Credentials
            </Button>
          ) : null}
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            {stored ? "Replace My Credentials" : "Save My Credentials"}
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={removing}
        title="Remove your credentials?"
        confirm="Remove Credentials"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => {
          setRemoving(false);
          remove.reset();
        }}
      >
        <p>
          Your token and headers are deleted. The server's tools stop working for you until you
          enter them again.
        </p>
      </ConfirmDialog>
    </>
  );
}

/** The user's own way in: credentials, a sign-in, or nothing when the server needs none. */
function Own({ server }: { server: SharedToolServerResponse }) {
  const store = useStore();
  if (server.authMode === "oauth") {
    return (
      <SignInPanel
        id={server.id}
        state={server.signIn ?? "needs_sign_in"}
        mark={sharedMark(server)}
        poll={{
          queryKey: keys.sharedToolServer(server.id),
          queryFn: (signal) => fetchSharedToolServer(server.id, signal),
        }}
        start={(linkState) => startOwnSignIn(server.id, linkState)}
        confirm={confirmOwnSignIn}
        signOut={() => signOutOwn(server.id)}
        store={store}
        intro="You sign in with your own account, so the server answers with what you may see. Requests carry your access token, renewed when it expires."
      />
    );
  }
  if (server.authMode === "headers" && server.credentials === "per_user") {
    return <OwnCredentials server={server} />;
  }
  if (server.authMode === "headers") {
    return (
      <p className="text-sm text-muted">
        Your administrator's credentials are used for everyone. There is nothing to enter.
      </p>
    );
  }
  return <p className="text-sm text-muted">This server needs no credentials.</p>;
}

/**
 * Settings, Tool servers, one server shared with the caller: its tools and their modes, read
 * only, and the caller's own credentials or sign-in. The server never sends its address,
 * command, headers, or anyone else's credentials.
 */
export function SharedToolServerDetails({ id }: { id: string }) {
  const server = useQuery({
    queryKey: keys.sharedToolServer(id),
    queryFn: ({ signal }) => fetchSharedToolServer(id, signal),
  });
  const data = server.data;

  return (
    <SettingsPage
      title="Tool Server"
      heading={data?.name}
      description={
        data ? (
          <span className="flex flex-wrap items-center gap-2">
            Shared by your administrator.
            <Badge tone="accent">Shared</Badge>
            {data.enabled ? null : <Badge>Off</Badge>}
          </span>
        ) : undefined
      }
      back={BACK}
    >
      <QueryState query={server} back={BACK}>
        {data ? (
          <>
            <Section
              title="Tools"
              description={`${plural(data.tools.length, "tool")}. Off, Ask, or Auto is set by your administrator.`}
            >
              {data.tools.length === 0 ? (
                <p className="text-sm text-muted">The server lists no tools yet.</p>
              ) : (
                <ul className="divide-y divide-line">
                  {data.tools.map((tool) => (
                    <ToolRow key={tool.name} tool={tool} />
                  ))}
                </ul>
              )}
            </Section>
            <Section
              title={data.authMode === "oauth" ? "Your Sign-In" : "Your Credentials"}
              description="Only you can use these."
            >
              <Own server={data} />
            </Section>
          </>
        ) : null}
      </QueryState>
    </SettingsPage>
  );
}

function Row({ server }: { server: SharedToolServerResponse }) {
  return (
    <li>
      <Link to={link.toolServer(server.id)} className="list-row">
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
            <span className="break-words">{server.name}</span>
            <Badge tone="accent">Shared</Badge>
            {server.enabled ? null : <Badge>Off</Badge>}
            {needsSetup(server) ? <Badge tone="warn">{setupLabel(server)}</Badge> : null}
          </p>
          <p className="truncate text-sm text-muted">{plural(server.tools.length, "tool")}</p>
        </div>
        <LuChevronRight aria-hidden className="shrink-0 text-muted" />
      </Link>
    </li>
  );
}

/** The "Shared with you" group of Settings, Tool servers (regular users). */
export function SharedToolServers() {
  const shared = useQuery({
    queryKey: keys.sharedToolServers,
    queryFn: ({ signal }) => fetchSharedToolServers(signal),
  });
  if (shared.isSuccess && shared.data.length === 0) return null;

  return (
    <Section
      title="Shared with You"
      description="Shared by your administrator. You can use their tools; you cannot change them."
    >
      <QueryState query={shared}>
        <ul className="list-panel">
          {(shared.data ?? []).map((server) => (
            <Row key={server.id} server={server} />
          ))}
        </ul>
      </QueryState>
    </Section>
  );
}
