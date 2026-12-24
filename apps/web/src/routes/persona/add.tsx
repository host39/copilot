import type { PersonaKind } from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { createPersona } from "@web/api/routes/personas";
import Button from "@web/components/Button/Button";
import { useModal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { IconField } from "@web/components/EmojiPicker/IconField";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextArea } from "@web/components/Form/TextArea";
import { TextField } from "@web/components/Form/TextField";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { groupModels } from "@web/components/ModelPicker/models";
import { RoleFields } from "@web/components/Persona/RoleFields";
import { KIND_LABELS, newRole } from "@web/components/Persona/roles";
import { useFeatures } from "@web/hooks/useFeatures";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { NAME_MAX_CHARS, newPersonaSchema } from "@web/routes/persona/forms";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

const INSTRUCTIONS: Record<PersonaKind, { label: string; placeholder: string }> = {
  assistant: {
    label: "Personality and Instructions",
    placeholder:
      "You are warm and direct, with a dry sense of humor. Keep answers short, and say so when you are not sure.",
  },
  agent: {
    label: "Instructions",
    placeholder: "Track what I eat. Always say which thread or memory each number came from.",
  },
};

/**
 * New Assistant and New Agent, in their dialogs. Files, tools, and memories come next, on its
 * page, which replaces the dialog once it exists. A server without agents has only assistants
 * with privileges, so the form asks for no role there.
 */
export default function AddPersona({ kind }: { kind: PersonaKind }) {
  const navigate = useNavigate();
  const client = useQueryClient();
  const modal = useModal();
  const { specialists } = useFeatures();
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const [typed, setTyped] = useState(false);
  const [icon, setIcon] = useState("");
  const [role, setRole] = useState(() => newRole(kind));
  const form = useSubmit(newPersonaSchema, createPersona, (persona) => {
    void client.invalidateQueries({ queryKey: keys.personas });
    navigate(link.persona(persona.id), { replace: true });
  });
  useModalBusy(form.busy);
  useModalDirty((typed || icon !== "") && !form.busy);
  const noun = KIND_LABELS[kind];

  return (
    <form
      noValidate
      className="space-y-4"
      onChange={() => setTyped(true)}
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        void form.submit({
          name: data.get("name") ?? "",
          icon,
          instructions: data.get("instructions") ?? "",
          defaultModelId: data.get("model") ?? "",
          ...(specialists ? role : { ...role, privileged: true }),
        });
      }}
    >
      <PageTitle page={`New ${noun}`} />
      <FormAlert>{form.alert}</FormAlert>
      <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
        <TextField
          label="Name"
          name="name"
          required
          maxLength={NAME_MAX_CHARS}
          autoComplete="off"
          autoFocus
          data-autofocus
          error={form.errors.name}
        />
        <IconField value={icon} onChange={setIcon} error={form.errors.icon} />
      </div>
      <TextArea
        label={INSTRUCTIONS[kind].label}
        name="instructions"
        rows={kind === "assistant" ? 8 : 4}
        placeholder={INSTRUCTIONS[kind].placeholder}
        hint="The system prompt of every thread with it."
        error={form.errors.instructions}
      />
      {BUILD_SPECIALISTS && specialists ? (
        <RoleFields value={role} onChange={setRole} errors={form.errors} />
      ) : null}
      <Select label="Model" name="model" defaultValue="" disabled={!models.isSuccess}>
        <option value="">The Usual Default</option>
        {groupModels(models.data ?? []).map((group) => (
          <optgroup key={group.providerId} label={group.provider}>
            {group.models.map((model) => (
              <option key={model.id} value={model.id}>
                {model.displayName}
              </option>
            ))}
          </optgroup>
        ))}
      </Select>
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={modal?.close} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          {`Create ${noun}`}
        </Button>
      </div>
    </form>
  );
}
