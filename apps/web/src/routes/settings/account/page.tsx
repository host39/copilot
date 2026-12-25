import { type UserResponse, updateProfileRequestSchema } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { updateProfile } from "@web/api/routes/auth";
import { addWay } from "@web/api/routes/encryption";
import { keys } from "@web/api/routes/keys";
import { changePassword } from "@web/api/routes/password";
import { useUser } from "@web/auth/session";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextField } from "@web/components/Form/TextField";
import { Section } from "@web/components/Settings/Section";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { text } from "@web/forms";
import { useEncryption } from "@web/hooks/useEncryption";
import { useSubmit } from "@web/hooks/useSubmit";
import { passwordSchema } from "@web/routes/settings/account/password";
import { useState } from "react";

function Profile({ user }: { user: UserResponse }) {
  const client = useQueryClient();
  const [notice, setNotice] = useState<string>();
  const form = useSubmit(updateProfileRequestSchema, updateProfile, (saved) => {
    client.setQueriesData<UserResponse>({ queryKey: ["auth", "me"] }, saved);
    setNotice("Saved.");
  });

  return (
    <Section title="Profile" description={`You sign in as @${user.username}.`}>
      <form
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          setNotice(undefined);
          void form.submit({ displayName: text(new FormData(event.currentTarget), "displayName") });
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        <TextField
          label="Display Name"
          name="displayName"
          autoComplete="name"
          defaultValue={user.displayName}
          required
          error={form.errors.displayName}
        />
        <div className="flex justify-end">
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            Save Name
          </Button>
        </div>
      </form>
    </Section>
  );
}

const kept = () => true;
const lost = () => false;

function Password({ username }: { username: string }) {
  const client = useQueryClient();
  const [notice, setNotice] = useState<string>();
  const [round, setRound] = useState(0);
  const encryption = useEncryption();
  const unlocks = encryption.data?.ways.some((way) => way.kind === "password") ?? false;
  const change = async (input: { current: string; new: string }) => {
    const exportKey = await changePassword({ username, ...input });
    // The old password unlocked the account, so the new one takes its place.
    const isKept = !unlocks || (await addWay("password", exportKey).then(kept, lost));
    await encryption.refetch();
    return isKept;
  };
  const form = useSubmit(passwordSchema, change, (isKept) => {
    setRound((value) => value + 1);
    setNotice(
      isKept
        ? "Password changed. Your other devices were signed out."
        : "Password changed, but it does not unlock your account yet. Renew it in Encryption."
    );
    void client.invalidateQueries({ queryKey: keys.sessions });
  });

  return (
    <Section
      title="Password"
      description="Changing it signs out every other device. This one stays signed in."
    >
      <form
        key={round}
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          setNotice(undefined);
          const data = new FormData(event.currentTarget);
          void form.submit({
            current: data.get("current") ?? "",
            new: data.get("new") ?? "",
            confirm: data.get("confirm") ?? "",
          });
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <FormNotice>{notice}</FormNotice>
        {/* Password managers pair the new password with this account. */}
        <input type="text" autoComplete="username" value={username} hidden readOnly />
        <TextField
          label="Current Password"
          name="current"
          type="password"
          autoComplete="current-password"
          required
          error={form.errors.current}
        />
        <TextField
          label="New Password"
          name="new"
          type="password"
          autoComplete="new-password"
          required
          hint="At least 12 characters."
          error={form.errors.new}
        />
        <TextField
          label="Repeat the New Password"
          name="confirm"
          type="password"
          autoComplete="new-password"
          required
          error={form.errors.confirm}
        />
        <div className="flex justify-end">
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            {form.wait > 0 ? `Try Again in ${form.wait} s` : "Change Password"}
          </Button>
        </div>
      </form>
    </Section>
  );
}

/** Settings, Account: profile and password. */
export default function AccountPage() {
  const user = useUser();
  return (
    <SettingsPage title="Account">
      <Profile user={user} />
      <Password username={user.username} />
    </SettingsPage>
  );
}
