import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { ProviderFields, providerValues } from "@web/components/Settings/ProviderFields";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { TagEditor } from "@web/components/Tags/TagEditor";
import { useSubmit } from "@web/hooks/useSubmit";
import path, { link } from "@web/routes/path";
import type { HeaderRow } from "@web/routes/settings/headers";
import {
  CHOICES,
  type Choice,
  type ConnectState,
  connect,
  providerSchema,
  TAGS_HINT,
} from "@web/routes/settings/providers/presets";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

/** Settings, Providers, Add: saves the connection, tests it, and opens its page with the result. */
export function AddProvider() {
  const [pick, setPick] = useState<Choice>(CHOICES[0] as Choice);
  const [rows, setRows] = useState<HeaderRow[]>([]);
  const [tags, setTags] = useState<string[]>([]);
  const client = useQueryClient();
  const navigate = useNavigate();
  const form = useSubmit(providerSchema(pick), connect, (connected) => {
    void client.invalidateQueries({ queryKey: keys.providers });
    void client.invalidateQueries({ queryKey: keys.models });
    const state: ConnectState = { refresh: connected.refresh, problem: connected.problem };
    navigate(link.provider(connected.provider.id), { replace: true, state });
  });

  return (
    <SettingsPage
      title="Add Provider"
      back={{ to: path.providers, label: "Providers" }}
      description="Copilot tests the connection by listing its models."
    >
      <form
        noValidate
        className="max-w-2xl space-y-6"
        onSubmit={(event) => {
          event.preventDefault();
          // Tags belong to an own server (a LiteLLM proxy); the form asks for them only there.
          const sent = pick.preset === "custom" ? tags : [];
          void form.submit(providerValues(new FormData(event.currentTarget), rows, sent));
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <ProviderFields
          pick={pick}
          onPick={setPick}
          rows={rows}
          onRows={setRows}
          errors={form.errors}
          tags={
            <TagEditor
              label="LiteLLM tags (optional)"
              value={tags}
              onChange={setTags}
              error={form.errors.tags}
              hint={`${TAGS_HINT} For example restricted or team:core.`}
            />
          }
        />
        <div className="flex justify-end">
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            {form.busy ? "Connecting" : "Add and Test"}
          </Button>
        </div>
      </form>
    </SettingsPage>
  );
}
