import type { SharedProviderResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchSharedProviders } from "@web/api/routes/sharing";
import { Badge } from "@web/components/Badge/Badge";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { plural } from "@web/routes/settings/format";
import { presetLabel } from "@web/routes/settings/providers/presets";

/** One shared connection, read-only: its name, provider type, and the models granted to the user. */
function Row({ provider }: { provider: SharedProviderResponse }) {
  return (
    <li className="px-3.5 py-2.5">
      <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
        <span className="break-words">{provider.name}</span>
        <Badge tone="accent">Shared</Badge>
      </p>
      <p className="text-sm text-muted">{presetLabel(provider.kind, provider.preset)}</p>
      <details className="mt-1">
        <summary className="cursor-pointer text-sm text-muted">
          {plural(provider.models.length, "model")}
        </summary>
        <ul className="mt-1 space-y-0.5 text-sm">
          {provider.models.map((model) => (
            <li key={model.id} className="break-words">
              {model.displayName}
            </li>
          ))}
        </ul>
      </details>
    </li>
  );
}

/**
 * What administrators share with a regular user: no edit controls, and no key, address, headers,
 * or tags (the server never sends them).
 */
export function SharedProviders() {
  const shared = useQuery({
    queryKey: keys.sharedProviders,
    queryFn: ({ signal }) => fetchSharedProviders(signal),
  });
  if (shared.isSuccess && shared.data.length === 0) return null;

  return (
    <Section
      title="Shared with You"
      description="Shared by your administrator. You can chat with these models but not change the connections."
    >
      <QueryState query={shared}>
        <ul className="list-panel">
          {(shared.data ?? []).map((provider) => (
            <Row key={provider.id} provider={provider} />
          ))}
        </ul>
      </QueryState>
    </Section>
  );
}
