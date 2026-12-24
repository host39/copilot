import type { ToolServerResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchToolServers } from "@web/api/routes/tool-servers";
import { isAdmin, useUser } from "@web/auth/session";
import { Badge } from "@web/components/Badge/Badge";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useEncrypted } from "@web/hooks/useEncryption";
import path, { link } from "@web/routes/path";
import { plural } from "@web/routes/settings/format";
import { SharedToolServers } from "@web/routes/settings/tool-server/shared";
import { needsSignIn, signInBadge } from "@web/routes/settings/tool-server/sign-in";
import { location } from "@web/routes/settings/tool-server/stdio";
import { LuChevronRight, LuPlus, LuServer } from "react-icons/lu";
import { Link } from "react-router-dom";

function Row({ server }: { server: ToolServerResponse }) {
  const tools = server.tools === null ? "Not tested yet" : plural(server.tools.length, "tool");
  return (
    <li>
      <Link to={link.toolServer(server.id)} className="list-row">
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
            <span className="break-words">{server.name}</span>
            {server.shared ? <Badge tone="accent">Shared</Badge> : null}
            {server.enabled ? null : <Badge>Off</Badge>}
            {server.reviewRequired ? <Badge tone="warn">Review changes</Badge> : null}
            {needsSignIn(server) ? (
              <Badge tone="warn">{signInBadge(server.oauth?.state ?? "needs_sign_in").label}</Badge>
            ) : null}
            {server.approval === "auto" ? <Badge tone="accent">Auto</Badge> : null}
            {server.transport === "http" ? null : (
              <Badge>{server.transport === "plugin" ? "Plugin" : "Program"}</Badge>
            )}
            {server.device && !server.device.online ? <Badge>Not Connected</Badge> : null}
          </p>
          <p className="truncate text-sm text-muted">{`${tools} · ${location(server)}`}</p>
        </div>
        <LuChevronRight aria-hidden className="shrink-0 text-muted" />
      </Link>
    </li>
  );
}

/** Settings, Tool servers: the caller's MCP servers. */
export default function ToolServersPage() {
  const admin = isAdmin(useUser());
  const encrypted = useEncrypted();
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const list = servers.data ?? [];

  return (
    <SettingsPage
      title="Tool Servers"
      description="MCP servers whose tools the model can call. Turn them on per assistant, agent, or thread."
      actions={
        <Link to={path.toolServerNew} className="button-link">
          <LuPlus aria-hidden />
          Add Tool Server
        </Link>
      }
    >
      <QueryState query={servers}>
        {list.length === 0 ? (
          <div className="empty-state">
            <LuServer aria-hidden className="size-5 text-muted" />
            <p className="text-sm font-medium">No tool servers yet</p>
            <p className="text-sm text-muted">
              Add a remote MCP server by its address, with a token, headers, or a sign-in when it
              needs them.
            </p>
          </div>
        ) : (
          <ul className="list-panel">
            {list.map((server) => (
              <Row key={server.id} server={server} />
            ))}
          </ul>
        )}
      </QueryState>
      {admin || encrypted ? null : <SharedToolServers />}
    </SettingsPage>
  );
}
