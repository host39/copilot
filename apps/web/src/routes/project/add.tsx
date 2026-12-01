import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { createProject } from "@web/api/routes/projects";
import Button from "@web/components/Button/Button";
import { useModal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { IconField } from "@web/components/EmojiPicker/IconField";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextArea } from "@web/components/Form/TextArea";
import { TextField } from "@web/components/Form/TextField";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { NAME_MAX_CHARS, projectSchema } from "@web/routes/project/forms";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

/**
 * New project, in its dialog: a name, an optional emoji from the picker, and instructions. Files, model, and
 * tools come next, on the project's page, which replaces the dialog once the project exists.
 */
export default function AddProject() {
  const navigate = useNavigate();
  const client = useQueryClient();
  const modal = useModal();
  const [typed, setTyped] = useState(false);
  const [icon, setIcon] = useState("");
  const form = useSubmit(projectSchema, createProject, (project) => {
    void client.invalidateQueries({ queryKey: keys.projects });
    navigate(link.project(project.id), { replace: true });
  });
  useModalBusy(form.busy);
  useModalDirty((typed || icon !== "") && !form.busy);

  return (
    <form
      noValidate
      className="space-y-4"
      onChange={(event) => {
        const data = new FormData(event.currentTarget);
        setTyped(["name", "instructions"].some((name) => String(data.get(name) ?? "") !== ""));
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        void form.submit({
          name: data.get("name") ?? "",
          icon: data.get("icon") ?? "",
          instructions: data.get("instructions") ?? "",
        });
      }}
    >
      <PageTitle page="New Project" />
      <p className="text-sm text-muted">
        Add files, a default model, and tools on the project's page once it exists.
      </p>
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
        label="Instructions"
        name="instructions"
        rows={6}
        hint="The system prompt of every chat in the project."
        error={form.errors.instructions}
      />
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={modal?.close} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          Create Project
        </Button>
      </div>
    </form>
  );
}
