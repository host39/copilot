import type { ChatAccess, ProjectResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { saveAccess } from "@web/api/routes/access";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { createProject, updateProject } from "@web/api/routes/projects";
import { saveSpecialist } from "@web/api/routes/specialists";
import { AccessPicker } from "@web/components/Access/AccessForm";
import Button from "@web/components/Button/Button";
import { useModal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { IconField } from "@web/components/EmojiPicker/IconField";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextArea } from "@web/components/Form/TextArea";
import { TextField } from "@web/components/Form/TextField";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { groupModels } from "@web/components/ModelPicker/models";
import { RoleFields } from "@web/components/Specialists/RoleFields";
import {
  NEW_ROLE,
  type Role,
  roleSchema,
  TIER_LABELS,
  useSpecialistsChanged,
} from "@web/components/Specialists/specialists";
import { useFeatures } from "@web/hooks/useFeatures";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { NAME_MAX_CHARS, projectSchema } from "@web/routes/project/forms";
import { useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { z } from "zod";

/** What the form sends: the project, then its role. */
export const agentSchema = projectSchema
  .extend({ defaultModelId: z.string() })
  .transform(({ defaultModelId, ...project }) => ({
    ...project,
    ...(defaultModelId ? { defaultModelId } : {}),
  }))
  .and(roleSchema.transform((role) => ({ role })));

/** A project's chats read each other until the user picks something else. */
const DEFAULT_ACCESS: ChatAccess = { mode: "project", chatIds: [] };

/**
 * New Agent and New Assistant, in their dialogs: a project with a role. Files, tools, and memories come next, on its
 * page, which replaces the dialog once it exists.
 */
export default function AddAgent({ assistant = false }: { assistant?: boolean }) {
  const navigate = useNavigate();
  const modal = useModal();
  const features = useFeatures();
  const changed = useSpecialistsChanged();
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const [typed, setTyped] = useState(false);
  const [icon, setIcon] = useState("");
  const [role, setRole] = useState<Role>(assistant ? { ...NEW_ROLE, tier: "assistant" } : NEW_ROLE);
  const [access, setAccess] = useState<ChatAccess>(DEFAULT_ACCESS);
  // The project a failed try left behind: the next one goes on with it, not with a second one.
  const made = useRef<ProjectResponse | null>(null);
  const form = useSubmit(
    agentSchema,
    async ({ role: specialist, ...body }) => {
      const project = made.current
        ? await updateProject(made.current.id, body)
        : await createProject(body);
      made.current = project;
      await saveSpecialist(project.id, specialist);
      if (access.mode !== DEFAULT_ACCESS.mode) await saveAccess({ projectId: project.id }, access);
      return project;
    },
    (project) => {
      changed();
      navigate(link.project(project.id), { replace: true });
    }
  );
  useModalBusy(form.busy);
  useModalDirty(typed && !form.busy);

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
          ...role,
        });
      }}
    >
      <PageTitle page={assistant ? "New Assistant" : "New Agent"} />
      <FormAlert>{form.alert}</FormAlert>
      <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
        <TextField
          label="Name"
          name="name"
          required
          maxLength={NAME_MAX_CHARS}
          autoComplete="off"
          data-autofocus
          error={form.errors.name}
        />
        <IconField value={icon} onChange={setIcon} error={form.errors.icon} />
      </div>
      {assistant ? null : (
        <RoleFields
          tiers={["agent", "expert"]}
          value={role}
          onChange={setRole}
          errors={form.errors}
        />
      )}
      <TextArea
        label={assistant ? "Personality and Instructions" : "Instructions"}
        name="instructions"
        rows={assistant ? 8 : 4}
        placeholder={
          assistant
            ? "You are warm and direct, with a dry sense of humor. Keep answers short, and say so when you are not sure."
            : "Track what I eat. Always say which chat or memory each number came from."
        }
        hint={assistant ? "The system prompt of every chat with it." : undefined}
        error={form.errors.instructions}
      />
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
      {features.retrieval && !assistant ? (
        <AccessPicker value={access} onChange={setAccess} inProject />
      ) : null}
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={modal?.close} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          {`Create ${TIER_LABELS[role.tier]}`}
        </Button>
      </div>
    </form>
  );
}
