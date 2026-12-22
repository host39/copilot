import type { ProviderResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProviders } from "@web/api/routes/providers";
import { fetchCapabilities } from "@web/api/routes/tool-servers";
import { Badge } from "@web/components/Badge/Badge";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { link } from "@web/routes/path";
import { plural } from "@web/routes/settings/format";
import { presetLabel } from "@web/routes/settings/providers/labels";
import { lazy, Suspense } from "react";
import { LuChevronRight, LuPlug } from "react-icons/lu";
import { Link } from "react-router-dom";

const EmbeddingModel = BUILD_RAG
  ? lazy(() => import("@web/components/Settings/EmbeddingModel"))
  : null;

function Row({ provider }: { provider: ProviderResponse }) {
  const preset = presetLabel(provider.kind, provider.preset);
  return (
    <li>
      <Link to={link.provider(provider.id)} className="list-row">
        <div className="min-w-0 flex-1">
          <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
            <span className="break-words">{provider.name}</span>
            {provider.audience === "everyone" ? (
              <Badge tone="accent">Everyone</Badge>
            ) : (
              <Badge>Selected Users</Badge>
            )}
            {provider.status?.error ? <Badge tone="danger">Not working</Badge> : null}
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

/** Settings, Providers: the AI connections of the server's providers file (administrators). */
export default function ProvidersPage() {
  const providers = useQuery({
    queryKey: keys.providers,
    queryFn: ({ signal }) => fetchProviders(signal),
  });
  const capabilities = useQuery({
    queryKey: keys.capabilities,
    queryFn: ({ signal }) => fetchCapabilities(signal),
  });
  const list = providers.data ?? [];

  return (
    <SettingsPage
      title="Providers"
      description="The AI connections of this server. They are set in its providers file and change when it restarts."
    >
      <QueryState query={providers}>
        {list.length === 0 ? (
          <div className="empty-state">
            <LuPlug aria-hidden className="size-5 text-muted" />
            <p className="text-sm font-medium">No providers yet</p>
            <p className="text-sm text-muted">
              Point PROVIDERS_FILE at a file with your AI connections and restart the server.
            </p>
          </div>
        ) : (
          <ul className="list-panel">
            {list.map((provider) => (
              <Row key={provider.id} provider={provider} />
            ))}
          </ul>
        )}
      </QueryState>
      {EmbeddingModel && capabilities.data?.embeddingService ? (
        <Suspense fallback={null}>
          <EmbeddingModel />
        </Suspense>
      ) : null}
    </SettingsPage>
  );
}
