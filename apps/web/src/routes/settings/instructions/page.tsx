import { updateSettingsRequestSchema } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { updateSettings } from "@web/api/routes/settings";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextArea } from "@web/components/Form/TextArea";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useSubmit } from "@web/hooks/useSubmit";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import { useState } from "react";

/** Settings, Personal Instructions: what every chat starts with. */
export default function InstructionsPage() {
  const settings = useSettingsQuery();
  const client = useQueryClient();
  const [notice, setNotice] = useState<string>();
  const form = useSubmit(updateSettingsRequestSchema, updateSettings, (saved) => {
    client.setQueryData(keys.settings, saved);
    setNotice("Saved.");
  });

  return (
    <SettingsPage
      title="Personal Instructions"
      description="Sent with every thread, before an assistant's or agent's instructions. Tell the model about yourself or how you like answers."
    >
      <QueryState query={settings}>
        <form
          noValidate
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            setNotice(undefined);
            const value = new FormData(event.currentTarget).get("instructions");
            void form.submit({ instructions: typeof value === "string" ? value : "" });
          }}
        >
          <FormAlert>{form.alert}</FormAlert>
          <FormNotice>{notice}</FormNotice>
          <TextArea
            label="Instructions"
            name="instructions"
            rows={12}
            defaultValue={settings.data?.instructions ?? ""}
            placeholder="For example: I am a software developer. Keep answers short."
            error={form.errors.instructions}
          />
          <div className="flex justify-end">
            <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
              Save Instructions
            </Button>
          </div>
        </form>
      </QueryState>
    </SettingsPage>
  );
}
