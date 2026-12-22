// rsauth's user administration (`/admin/users*`), for administrators only. Every change to an
// account signs that account out on every device.

import {
  type EnrollmentResponse,
  enrollmentBodySchema,
  type InviteUserRequest,
  type UpdateUserRequest,
  type UserResponse,
  userBodySchema,
  userListBodySchema,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** Accounts per page of `GET /admin/users` (the server's maximum). */
export const USERS_PAGE = 100;

export type UserPage = { items: UserResponse[]; total: number };

/** `GET /admin/users`: one page of accounts and the total count. */
export async function fetchUsers(offset = 0, signal?: AbortSignal): Promise<UserPage> {
  return apiFetch(API.auth.users, userListBodySchema, {
    query: { offset, limit: USERS_PAGE },
    signal,
  });
}

/** `GET /admin/users/{id}`. */
export async function fetchUser(userId: string, signal?: AbortSignal): Promise<UserResponse> {
  return (await apiFetch(API.auth.user(userId), userBodySchema, { signal })).data;
}

/** `POST /admin/users/invite`: an account whose owner sets the password with the enrollment. */
export async function inviteUser(body: InviteUserRequest): Promise<EnrollmentResponse> {
  return (await apiFetch(API.auth.inviteUser, enrollmentBodySchema, { method: "POST", body })).data;
}

/**
 * `POST /admin/users/{id}/enroll`: drops the account's password, unlocks it, signs it out
 * everywhere, and answers a new enrollment.
 */
export async function enrollUser(userId: string): Promise<EnrollmentResponse> {
  const path = API.auth.enrollUser(userId);
  return (await apiFetch(path, enrollmentBodySchema, { method: "POST" })).data;
}

/**
 * `PATCH /admin/users/{id}`: display name, role, or disabled. The server refuses to leave no
 * enabled administrator (`LAST_ADMINISTRATOR`).
 */
export async function updateUser(userId: string, body: UpdateUserRequest): Promise<UserResponse> {
  return (await apiFetch(API.auth.user(userId), userBodySchema, { method: "PATCH", body })).data;
}

/** `POST /admin/users/{id}/approve`: lets in an account that waits for approval. */
export async function approveUser(userId: string): Promise<void> {
  await apiRequest(API.auth.approveUser(userId), { method: "POST" });
}

/** `POST /admin/users/{id}/unlock`: ends a lockout after failed sign-ins. */
export async function unlockUser(userId: string): Promise<void> {
  await apiRequest(API.auth.unlockUser(userId), { method: "POST" });
}

/** `DELETE /admin/users/{id}`: deletes the account and all of its Copilot data. */
export async function deleteUser(userId: string): Promise<void> {
  await apiRequest(API.auth.user(userId), { method: "DELETE" });
}

/** Every account, page after page (the Access sections list them to pick from). */
export async function fetchEveryUser(signal?: AbortSignal): Promise<UserResponse[]> {
  const all: UserResponse[] = [];
  for (;;) {
    const page = await fetchUsers(all.length, signal);
    all.push(...page.items);
    if (page.items.length === 0 || all.length >= page.total) return all;
  }
}
