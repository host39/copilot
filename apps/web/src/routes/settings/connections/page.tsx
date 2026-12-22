import type { ConnectionResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { fetchConnections } from "@web/api/routes/encryption";
import { keys } from "@web/api/routes/keys";
import { Badge } from "@web/components/Badge/Badge";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import path, { link } from "@web/routes/path";
import { BackgroundModelsSection } from "@web/routes/settings/connections/background-models";
import { plural } from "@web/routes/settings/format";
import { presetLabel } from "@web/routes/settings/providers/labels";
import { LuChevronRight, LuPlug, LuPlus } from "react-icons/lu";
import { Link } from "react-router-dom";

function Row({ connection: { provider } }: { connection: ConnectionResponse }) {
  const preset = presetLabel(provider.kind, provider.preset);
  return (
    <li>
      <Link to={link.connection(provider.key)} className="list-row">
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
            <span className="break-words">{provider.name}</span>
            {provider.status?.error ? <Badge tone="danger">Not Working</Badge> : null}
          </p>
          <p className="truncate text-sm text-muted">
            {`${preset === provider.name ? "" : `${preset} · `}${plural(provider.models.length, "model")}`}
          </p>
        </div>
        <LuChevronRight aria-hidden className="shrink-0 text-muted" />
      </Link>
    </li>
  );
}

/** Settings, AI Connections: the providers an encrypted account brings itself. */
export default function ConnectionsPage() {
  const connections = useQuery({
    queryKey: keys.connections,
    queryFn: ({ signal }) => fetchConnections(signal),
  });
  const list = connections.data ?? [];
  return (
    <SettingsPage
      title="AI Connections"
      description="Your account is encrypted, so your devices ask the AI providers themselves. The connections are encrypted too and reach all your devices."
      actions={
        <Link to={path.connectionNew} className="button-link">
          <LuPlus aria-hidden />
          Add Connection
        </Link>
      }
    >
      <QueryState query={connections}>
        {list.length === 0 ? (
          <div className="empty-state">
            <LuPlug aria-hidden className="size-5 text-muted" />
            <p className="text-sm font-medium">No connections yet</p>
            <p className="text-sm text-muted">Add one to chat. You need a key of the provider.</p>
          </div>
        ) : (
          <div className="space-y-8">
            <ul className="list-panel">
              {list.map((connection) => (
                <Row key={connection.provider.key} connection={connection} />
              ))}
            </ul>
            <BackgroundModelsSection connections={list} />
          </div>
        )}
      </QueryState>
    </SettingsPage>
  );
}
