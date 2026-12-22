import { newPasswordSchema } from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { enroll } from "@web/api/routes/password";
import { useSignIn } from "@web/auth/session";
import { AuthCard } from "@web/components/Auth/AuthCard";
import { SubmitButton } from "@web/components/Auth/SubmitButton";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { useSubmit } from "@web/hooks/useSubmit";
import path from "@web/routes/path";
import { useEffect, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import { z } from "zod";

/** The enrollment, the new password, and a repeat that must match. */
export const enrollSchema = z
  .object({ enrollment: z.string(), password: newPasswordSchema, confirm: z.string() })
  .refine((input) => input.password === input.confirm, {
    message: "The passwords do not match.",
    path: ["confirm"],
  });

/** Where an administrator's link leads: the person sets their password and is signed in. */
export default function EnrollPage() {
  const signIn = useSignIn();
  const navigate = useNavigate();
  const { hash } = useLocation();
  const [enrollment] = useState(() => hash.slice(1));
  const client = useQueryClient();
  const form = useSubmit(enrollSchema, enroll, (response) => {
    // Another account may have been signed in here: none of its answers stay.
    client.clear();
    signIn(response);
    navigate(path.home, { replace: true });
  });

  // The link works once: keep it out of the address bar and the history.
  useEffect(() => {
    if (hash) navigate(path.enroll, { replace: true });
  }, [hash, navigate]);

  if (!enrollment || form.errors.enrollment) {
    return (
      <AuthCard
        title="Set Your Password"
        footer={
          <Link to={path.login} className="text-link">
            Sign In
          </Link>
        }
      >
        <p className="text-sm text-muted">
          This link has expired or was already used. Ask an administrator for a new one.
        </p>
      </AuthCard>
    );
  }

  return (
    <AuthCard title="Set Your Password">
      <form
        method="post"
        noValidate
        className="space-y-4"
        onSubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          void form.submit({
            enrollment,
            password: data.get("password") ?? "",
            confirm: data.get("confirm") ?? "",
          });
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <TextField
          label="New Password"
          name="password"
          type="password"
          autoComplete="new-password"
          required
          hint="At least 12 characters."
          error={form.errors.password}
        />
        <TextField
          label="Repeat Password"
          name="confirm"
          type="password"
          autoComplete="new-password"
          required
          error={form.errors.confirm}
        />
        <SubmitButton busy={form.busy} wait={form.wait}>
          Set Password
        </SubmitButton>
      </form>
    </AuthCard>
  );
}
