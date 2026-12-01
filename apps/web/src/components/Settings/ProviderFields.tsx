import { Switch } from "@web/components/Form/Switch";
import { TextField } from "@web/components/Form/TextField";
import { HeaderRows } from "@web/components/Settings/HeaderRows";
import { text } from "@web/forms";
import type { HeaderRow } from "@web/routes/settings/headers";
import { CHOICES, type Choice, HEADERS_HINT, hosted } from "@web/routes/settings/providers/presets";
import type { ReactNode } from "react";

type ProviderFieldsProps = {
  /** The chosen preset, or a hosted provider's own-server variant (`Choice.own`). */
  pick: Choice;
  onPick: (pick: Choice) => void;
  /** Custom header rows. */
  rows: HeaderRow[];
  onRows: (rows: HeaderRow[]) => void;
  errors: Record<string, string>;
  /** The first-run setup names the connection after its preset without asking. */
  askName?: boolean;
  /** The address of a connection being fixed (the first-run setup's Back). */
  baseUrl?: string;
  /** An own server's LiteLLM tags field, after the custom headers (Settings' add form). */
  tags?: ReactNode;
};

function addressHint(pick: Choice): string {
  if (pick.asks === "url") {
    return `Leave it empty to use ${pick.urlHint} on the Copilot server.`;
  }
  return pick.kind === "anthropic"
    ? "The address in front of /v1/messages."
    : "The address in front of /chat/completions, usually ending in /v1. Copilot asks the server whether it also has the Responses API.";
}

/**
 * The add-provider fields of Settings and the first-run setup: the preset as a radio group, a
 * "Use my own server" switch for OpenAI and Anthropic, then what the pick needs (a key, an
 * address, or both) and custom headers. Each field is keyed by the pick, and picking another
 * provider empties the header rows, so a key or header never follows the user to another
 * provider.
 */
export function ProviderFields({
  pick,
  onPick,
  rows,
  onRows,
  errors,
  askName = true,
  baseUrl,
  tags,
}: ProviderFieldsProps) {
  const base = hosted(pick);
  const own = base.own !== undefined && base.own.id === pick.id;
  return (
    <>
      <fieldset>
        <legend className="field-label">Provider</legend>
        <div className="mt-2 grid grid-cols-2 gap-2 sm:grid-cols-3">
          {CHOICES.map((option) => (
            <label key={option.id} className="choice-card min-h-12 items-center">
              <input
                type="radio"
                name="preset"
                value={option.id}
                checked={base.id === option.id}
                onChange={() => {
                  // Headers often hold credentials: they never follow the user to another provider.
                  onRows([]);
                  onPick(option);
                }}
                className="sr-only"
              />
              {option.label}
            </label>
          ))}
        </div>
      </fieldset>
      {base.own ? (
        <Switch
          label="Use my own server"
          hint={`LiteLLM, vLLM, or another gateway that speaks the ${base.label} API.`}
          checked={own}
          onChange={(event) => {
            // Headers meant for one server never follow the user to another.
            onRows([]);
            onPick(event.target.checked ? (base.own as Choice) : base);
          }}
        />
      ) : null}

      {askName ? (
        <TextField
          key={`${pick.id}-name`}
          label="Name (optional)"
          name="name"
          autoComplete="off"
          placeholder={pick.label}
          hint="Shown in the model picker. Leave it empty to use the provider's name."
          error={errors.name}
        />
      ) : null}
      {pick.asks !== "key" ? (
        <TextField
          key={`${pick.id}-url`}
          label={pick.asks === "url" ? "Server address (optional)" : "Server address"}
          name="baseUrl"
          type="url"
          inputMode="url"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder={pick.urlHint}
          defaultValue={baseUrl}
          hint={addressHint(pick)}
          error={errors.baseUrl}
        />
      ) : null}
      {pick.asks !== "url" ? (
        <TextField
          key={`${pick.id}-key`}
          label={pick.asks === "both" ? "API key (optional)" : "API key"}
          name="apiKey"
          type="password"
          autoComplete="off"
          spellCheck={false}
          hint="Stored encrypted on your server. It is never shown again."
          error={errors.apiKey}
        />
      ) : null}
      <HeaderRows rows={rows} onChange={onRows} error={errors.headers} hint={HEADERS_HINT} />
      {pick.preset === "custom" ? tags : null}
    </>
  );
}

/**
 * The add-provider fields of a submitted form, the header rows, and the LiteLLM tags, as
 * `providerSchema` input.
 */
export function providerValues(data: FormData, rows: HeaderRow[], tags: string[] = []) {
  return {
    name: text(data, "name"),
    baseUrl: text(data, "baseUrl"),
    apiKey: text(data, "apiKey"),
    rows,
    tags,
  };
}
