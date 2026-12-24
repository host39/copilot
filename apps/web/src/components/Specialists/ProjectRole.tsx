import type { ProjectResponse, SpecialistResponse } from "@copilot/contracts";
import { useMutation } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { deleteSpecialist, saveSpecialist } from "@web/api/routes/specialists";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { ProjectTile } from "@web/components/Project/ProjectTile";
import { RoleFields } from "@web/components/Specialists/RoleFields";
import {
  NEW_ROLE,
  type Role,
  roleLabel,
  roleSchema,
  useSpecialists,
  useSpecialistsChanged,
} from "@web/components/Specialists/specialists";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { useState } from "react";
import { Link } from "react-router-dom";

function RoleForm({
  project,
  role,
  experts,
  onDone,
}: {
  project: ProjectResponse;
  role: SpecialistResponse | undefined;
  /** How many private experts lose their role with this agent's. */
  experts: number;
  onDone: () => void;
}) {
  const changed = useSpecialistsChanged();
  const [value, setValue] = useState<Role>(
    role ? { tier: role.tier, parentId: role.parentId ?? "", purpose: role.purpose } : NEW_ROLE
  );
  const [typed, setTyped] = useState(false);
  const finish = () => {
    changed();
    onDone();
  };
  const form = useSubmit(roleSchema, (body) => saveSpecialist(project.id, body), finish);
  const remove = useMutation({
    mutationFn: () => deleteSpecialist(project.id),
    onSuccess: finish,
  });
  useModalBusy(form.busy || remove.isPending);
  useModalDirty(typed && !form.busy && !remove.isPending);
  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.submit(value);
      }}
    >
      <FormAlert>
        {form.alert ?? (remove.error ? describeError(remove.error).message : null)}
      </FormAlert>
      <RoleFields
        tiers={["assistant", "agent", "expert"]}
        value={value}
        onChange={(next) => {
          setTyped(true);
          setValue(next);
        }}
        errors={form.errors}
        projectId={project.id}
      />
      {role && experts > 0 ? (
        <p className="text-sm text-muted">
          Removing the role also makes its private experts plain projects again.
        </p>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2">
        {role ? (
          <Button
            variant="secondary"
            busy={remove.isPending}
            disabled={form.busy}
            onClick={() => remove.mutate()}
          >
            Remove Role
          </Button>
        ) : null}
        <Button type="submit" busy={form.busy} disabled={remove.isPending}>
          Save
        </Button>
      </div>
    </form>
  );
}

/** Whether the project is an assistant, an agent, or an expert, and an agent's own experts. */
export default function ProjectRole({ project }: { project: ProjectResponse }) {
  const specialists = useSpecialists();
  const all = specialists.data ?? [];
  const role = all.find((item) => item.projectId === project.id);
  const experts = all.filter((item) => item.parentId === project.id);
  return (
    <ProjectTile
      title="Role"
      action={role ? "Edit" : "Give"}
      dialog={role ? "Role" : "Give It a Role"}
      form={
        specialists.isSuccess
          ? (close) => (
              <RoleForm project={project} role={role} experts={experts.length} onDone={close} />
            )
          : undefined
      }
    >
      {specialists.isError ? (
        <FormAlert>{describeError(specialists.error).message}</FormAlert>
      ) : role ? (
        <div className="space-y-2">
          <Badge tone="accent">{roleLabel(role, all)}</Badge>
          <p className="break-words">
            {role.tier === "assistant" ? "You talk to it by its own name." : role.purpose}
          </p>
          {experts.length > 0 ? (
            <p className="break-words text-muted">
              {"Its Experts "}
              {experts.map((expert, index) => (
                <span key={expert.projectId}>
                  {index > 0 ? ", " : ""}
                  <Link to={link.project(expert.projectId)} className="text-link">
                    {expert.name}
                  </Link>
                </span>
              ))}
            </p>
          ) : null}
        </div>
      ) : (
        <p className="text-muted">
          A plain project. As an assistant it talks to you under its name, and as an agent or expert
          it gets work from others.
        </p>
      )}
    </ProjectTile>
  );
}
