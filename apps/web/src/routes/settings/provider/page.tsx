import type { ProviderResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProviders } from "@web/api/routes/providers";
import { Badge } from "@web/components/Badge/Badge";
import { FormAlert } from "@web/components/Form/FormAlert";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import path from "@web/routes/path";
import { ago } from "@web/routes/settings/format";
import { ProviderAccess } from "@web/routes/settings/provider/access";
import { presetLabel } from "@web/routes/settings/providers/labels";
import { useParams } from "react-router-dom";

/** The connection as the providers file sets it: rows without a value are left out. */
export function facts(provider: ProviderResponse): { label: string; value: string }[] {
  return [
    { label: "Id", value: provider.key },
    { label: "Type", value: presetLabel(provider.kind, provider.preset) },
    { label: "Address", value: provider.baseUrl },
    { label: "API key", value: provider.hasApiKey ? "Set" : "Not set" },
    { label: "Headers", value: provider.headerNames.join(", ") },
    { label: "LiteLLM tags", value: provider.tags.join(", ") },
    { label: "Last Checked", value: provider.status ? ago(provider.status.checkedAt) : "Not yet" },
  ].filter((row) => row.value !== "");
}

/** One connection of the providers file, read-only but for who may use it. */
export function ProviderDetails({ provider }: { provider: ProviderResponse }) {
  return (
    <>
      <FormAlert>{provider.status?.error}</FormAlert>
      <Section title="Connection" description="Set in the server's providers file.">
        <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-sm">
          {facts(provider).map((row) => (
            <div key={row.label} className="contents">
              <dt className="text-muted">{row.label}</dt>
              <dd className="min-w-0 break-words">{row.value}</dd>
            </div>
          ))}
        </dl>
      </Section>
      <ProviderAccess provider={provider} />
      <Section title="Models">
        {provider.models.length === 0 ? (
          <p className="text-sm text-muted">It has no models yet.</p>
        ) : (
          <ul className="list-panel">
            {provider.models.map((model) => (
              <li key={model.id} className="px-3.5 py-2.5 text-sm">
                <p className="flex flex-wrap items-center gap-2 font-medium">
                  <span className="break-words">{model.displayName}</span>
                  {model.available ? null : <Badge>No longer offered</Badge>}
                </p>
                <p className="break-all text-muted">{model.remoteId}</p>
              </li>
            ))}
          </ul>
        )}
      </Section>
    </>
  );
}

/** `/settings/providers/:providerId`. */
export default function ProviderPage() {
  const { providerId } = useParams();
  const providers = useQuery({
    queryKey: keys.providers,
    queryFn: ({ signal }) => fetchProviders(signal),
  });
  const provider = providers.data?.find((item) => item.id === providerId);
  return (
    <SettingsPage
      title="Provider"
      heading={provider?.name}
      back={{ to: path.providers, label: "Providers" }}
    >
      <QueryState query={providers}>
        {provider ? (
          <ProviderDetails key={provider.id} provider={provider} />
        ) : (
          <p className="text-sm text-muted">The providers file has no such connection.</p>
        )}
      </QueryState>
    </SettingsPage>
  );
}
