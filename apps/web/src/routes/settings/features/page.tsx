import type { Features, SettingsResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchCapabilities } from "@web/api/routes/tool-servers";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { Switch } from "@web/components/Form/Switch";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { builtFeatures } from "@web/hooks/useFeatures";
import { useSettingsQuery, useSwitches } from "@web/hooks/useSwitches";
import { LuLock } from "react-icons/lu";

type Feature = {
  setting: "search" | "documents" | "memories" | "specialists" | "plugins" | "statistics";
  /** What the server must have on; missing for what every server has. */
  needs?: keyof Features;
  label: string;
  hint: string;
};

export const FEATURES: Feature[] = [
  {
    setting: "search",
    needs: "retrieval",
    label: "Search in Files and Threads",
    hint: "Models look things up in a thread's files and in the threads it may read.",
  },
  {
    setting: "documents",
    needs: "rag",
    label: "Read Documents",
    hint: "Copilot reads the text of your PDF and Word files, so search finds it and every model can use it.",
  },
  {
    setting: "memories",
    needs: "memory",
    label: "Memory",
    hint: "Threads know the memories you keep.",
  },
  {
    setting: "specialists",
    needs: "specialists",
    label: "Ask Assistants and Agents",
    hint: "Assistants hand work to each other and to the agents you set up.",
  },
  {
    setting: "plugins",
    needs: "plugins",
    label: "Plugins",
    hint: "The plugins you installed apply to your threads.",
  },
  {
    setting: "statistics",
    label: "Answer Questions About Usage",
    hint: "Models can read the numbers in Settings, Usage, with the names of your assistants, agents, tools, and fullest threads. They get no messages this way.",
  },
];

function hintOf({ setting, hint }: Feature, services: DocumentServices): string {
  if (setting !== "documents") return hint;
  const { text, pictures } = services;
  return [
    hint,
    text &&
      `Their whole text and your notes are sent to ${text}, so search also finds what is said in other words.`,
    pictures && `Pictures of scanned pages are sent to ${pictures}, which reads them.`,
  ]
    .filter(Boolean)
    .join(" ");
}

const MESSAGE_TOKENS = [10_000, 25_000, 50_000, 100_000, 200_000, 500_000];

/** How much of a thread goes with every question. */
export function MessageLimit({
  tokens,
  busy,
  onChange,
}: {
  tokens: number;
  busy: boolean;
  onChange: (tokens: number) => void;
}) {
  // A limit set through the API stays in the list.
  const choices = [...new Set([...MESSAGE_TOKENS, tokens])].sort((left, right) => left - right);
  return (
    <Select
      label="Messages Sent With Each Question"
      hint="Older messages of the thread are summarized. More makes answers slower and dearer. Attached files do not count, and a model with a small context window gets less."
      value={tokens}
      disabled={busy}
      onChange={(event) => onChange(Number(event.target.value))}
    >
      {choices.map((choice) => (
        <option key={choice} value={choice}>
          {`Up to ${choice.toLocaleString("en-US")} Tokens`}
        </option>
      ))}
    </Select>
  );
}

/** Who gets what of the documents; `null` for nobody. */
export type DocumentServices = { text: string | null; pictures: string | null };

/** The switches, those the server has off locked. */
export function FeatureList({
  settings,
  features,
  services,
  busy,
  onChange,
}: {
  settings: SettingsResponse;
  features: Features;
  services: DocumentServices;
  busy: boolean;
  onChange: (body: Partial<SettingsResponse>) => void;
}) {
  return (
    <ul className="divide-y divide-line border-y border-line">
      {FEATURES.map((feature) => {
        const locked = feature.needs !== undefined && !features[feature.needs];
        return (
          <li key={feature.setting} className="py-3">
            <Switch
              label={feature.label}
              hint={
                locked ? (
                  <span className="inline-flex items-center gap-1">
                    <LuLock aria-hidden />
                    Turned Off by the Operator
                  </span>
                ) : (
                  hintOf(feature, services)
                )
              }
              checked={!locked && settings[feature.setting]}
              disabled={locked || busy}
              onChange={(event) => onChange({ [feature.setting]: event.target.checked })}
            />
          </li>
        );
      })}
    </ul>
  );
}

/** Settings, Features: what the server allows, and what the user wants of it. */
export default function FeaturesPage() {
  const settings = useSettingsQuery();
  const capabilities = useQuery({
    queryKey: keys.capabilities,
    queryFn: ({ signal }) => fetchCapabilities(signal),
  });
  const save = useSwitches();
  return (
    <SettingsPage
      title="Features"
      description="The operator sets what this server allows. You can turn features off for yourself."
    >
      <QueryState query={settings}>
        <QueryState query={capabilities}>
          <FormAlert>{save.error ? describeError(save.error).message : null}</FormAlert>
          {settings.data ? (
            <>
              <FeatureList
                settings={settings.data}
                features={builtFeatures(capabilities.data?.features)}
                services={{
                  text: capabilities.data?.embeddingService ?? null,
                  pictures: capabilities.data?.scanService ?? null,
                }}
                busy={save.isPending}
                onChange={(body) => save.mutate(body)}
              />
              <MessageLimit
                tokens={settings.data.messageTokens}
                busy={save.isPending}
                onChange={(messageTokens) => save.mutate({ messageTokens })}
              />
            </>
          ) : null}
        </QueryState>
      </QueryState>
    </SettingsPage>
  );
}
