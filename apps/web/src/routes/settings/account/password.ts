import { newPasswordSchema } from "@copilot/contracts";
import { z } from "zod";

/**
 * The change-password form: rsauth's rules for the new password, a required current one, and
 * a repeat that must match. It parses to `current` and `new`.
 */
export const passwordSchema = z
  .object({
    new: newPasswordSchema,
    current: z.string().min(1, "Enter your current password."),
    confirm: z.string(),
  })
  .refine((input) => input.new === input.confirm, {
    message: "The passwords do not match.",
    path: ["confirm"],
  })
  .transform(({ current, new: next }) => ({ current, new: next }));
