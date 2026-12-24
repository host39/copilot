// User administration in Settings: account states, role labels, password links, and the profile
// form, which sends only what changed.

import {
  type UpdateUserRequest,
  type UserResponse,
  type UserRole,
  updateUserRequestSchema,
} from "@copilot/contracts";
import type { BadgeTone } from "@web/components/Badge/Badge";
import { serverUrl } from "@web/config";
import path from "@web/routes/path";

/** Every role with what it means in Copilot v1 (`manager` acts as a plain user). */
export const ROLES: readonly { value: UserRole; label: string; hint: string }[] = [
  { value: "user", label: "User", hint: "Threads, assistants, and tools of their own." },
  { value: "manager", label: "Manager", hint: "The same as a user for now." },
  { value: "administrator", label: "Administrator", hint: "Also manages every account." },
];

export function roleLabel(role: UserRole): string {
  return ROLES.find((item) => item.value === role)?.label ?? role;
}

/** Whether failed sign-ins locked the account at `now`. */
export function isLocked(user: UserResponse, now: number = Date.now()): boolean {
  return user.lockedUntil !== undefined && Date.parse(user.lockedUntil) > now;
}

/** The badges an account shows in the list and on its page. */
export function accountBadges(
  user: UserResponse,
  now: number = Date.now()
): { label: string; tone: BadgeTone }[] {
  const badges: { label: string; tone: BadgeTone }[] = [];
  if (user.role === "administrator") badges.push({ label: "Administrator", tone: "accent" });
  else if (user.role === "manager") badges.push({ label: "Manager", tone: "neutral" });
  if (user.pending) badges.push({ label: "Waiting for Approval", tone: "warn" });
  if (user.disabled) badges.push({ label: "Disabled", tone: "danger" });
  if (isLocked(user, now)) badges.push({ label: "Locked", tone: "warn" });
  return badges;
}

/**
 * The link that sets an invited or reset account's password. The enrollment is in the fragment, so
 * it never reaches a server log or a `Referer` header.
 */
export function enrollmentLink(enrollment: string, server = serverUrl()): string {
  return `${server || globalThis.location?.origin}${path.enroll}#${enrollment}`;
}

/** The profile form of `user` (display name and role); parses to a `PATCH` body of what changed. */
export function profileSchema(user: UserResponse) {
  return updateUserRequestSchema
    .pick({ displayName: true, role: true })
    .required()
    .transform((input): UpdateUserRequest => {
      const body: UpdateUserRequest = {};
      if (input.displayName !== user.displayName) body.displayName = input.displayName;
      if (input.role !== user.role) body.role = input.role;
      return body;
    });
}
