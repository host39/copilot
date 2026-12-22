import {
  type EnrollmentResponse,
  inviteUserRequestSchema,
  type UserRole,
} from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { inviteUser } from "@web/api/routes/users";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { PasswordLink } from "@web/components/Settings/PasswordLink";
import { RolePicker } from "@web/components/Settings/RolePicker";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import path, { link } from "@web/routes/path";
import { useState } from "react";
import { Link } from "react-router-dom";

const BACK = { to: path.users, label: "Users" };

/** The new account and the link to hand over, shown once after creating it. */
function Created({
  enrollment,
  onAnother,
}: {
  enrollment: EnrollmentResponse;
  onAnother: () => void;
}) {
  return (
    <div className="card-panel space-y-4">
      <PasswordLink enrollment={enrollment} />
      <div className="flex flex-wrap gap-2">
        <Link to={link.user(enrollment.user.id)} className="button-link">
          Open Account
        </Link>
        <Button variant="secondary" onClick={onAnother}>
          Add Another User
        </Button>
      </div>
    </div>
  );
}

/** Settings, Users, Add (administrators only): an account with a role, and the link that sets its password. */
export function AddUser() {
  const client = useQueryClient();
  const [role, setRole] = useState<UserRole>("user");
  const [created, setCreated] = useState<EnrollmentResponse>();
  const [round, setRound] = useState(0);
  const form = useSubmit(inviteUserRequestSchema, inviteUser, (enrollment) => {
    void client.invalidateQueries({ queryKey: keys.users });
    setCreated(enrollment);
  });

  return (
    <SettingsPage title="Add User" back={BACK}>
      {created ? (
        <Created
          enrollment={created}
          onAnother={() => {
            setCreated(undefined);
            setRole("user");
            setRound((value) => value + 1);
          }}
        />
      ) : (
        <form
          key={round}
          noValidate
          className="max-w-2xl space-y-6"
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            void form.submit({
              username: text(data, "username"),
              displayName: text(data, "displayName"),
              role,
            });
          }}
        >
          <FormAlert>{form.alert}</FormAlert>
          <TextField
            label="Name"
            name="displayName"
            autoComplete="off"
            error={form.errors.displayName}
          />
          <TextField
            label="Username"
            name="username"
            autoComplete="off"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            hint="3 to 32 letters, digits, or underscores. They sign in with it."
            error={form.errors.username}
          />
          <RolePicker value={role} onChange={setRole} />
          <div className="flex justify-end">
            <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
              Create Account
            </Button>
          </div>
        </form>
      )}
    </SettingsPage>
  );
}
