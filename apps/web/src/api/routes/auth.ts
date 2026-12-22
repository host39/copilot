// rsauth's account routes, mounted under `/api`. Bodies and statuses follow its spec; the schemas
// come from `@rsauth/contracts` through `@copilot/contracts`. Passwords never leave the device:
// sign-in, registration, and a password change each take two round trips of OPAQUE messages.

import {
  opaqueEnrollStartBodySchema,
  opaqueLoginStartBodySchema,
  opaquePasswordStartBodySchema,
  opaqueRegisterStartBodySchema,
  type SessionResponse,
  type SetupStatusResponse,
  type SignInResponse,
  sessionListBodySchema,
  setupStatusBodySchema,
  signInBodySchema,
  type UpdateProfileRequest,
  type UserResponse,
  userBodySchema,
} from "@copilot/contracts";
import { ApiError, apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";
import { type Step, withOpaque } from "@web/auth/opaque/client";
import { isNative } from "@web/config";

/** `GET /auth/setup`: whether the first account is missing, and whether sign-ups are open. */
export async function fetchSetup(signal?: AbortSignal): Promise<SetupStatusResponse> {
  return (await apiFetch(API.auth.setup, setupStatusBodySchema, { signal })).data;
}

/** `GET /auth/me`: the signed-in user. */
export async function fetchMe(signal?: AbortSignal): Promise<UserResponse> {
  return (await apiFetch(API.auth.me, userBodySchema, { signal })).data;
}

/** The sign-in form. */
export type Credentials = { username: string; password: string };

const POST = { method: "POST" } as const;

const WRONG_PASSWORD = "Invalid username or password.";

/**
 * What the password of the last sign-in gives beside the session, for unlocking an encrypted
 * account: it follows from the password, never goes to the server, and is forgotten with the page.
 * `next` belongs to the server's new setup.
 */
export type ExportKeys = { current: string; next?: string };

let exportKeys: ExportKeys | undefined;

/** Hands the keys of the last sign-in over, once. */
export function takeExportKeys(): ExportKeys | undefined {
  const taken = exportKeys;
  exportKeys = undefined;
  return taken;
}

/** The two client steps that prove a password to the server. */
async function prove(step: Step, { username, password }: Credentials) {
  const { clientLoginState, startLoginRequest } = await step("startLogin", { password });
  const { data } = await apiFetch(API.auth.opaqueLoginStart, opaqueLoginStartBodySchema, {
    ...POST,
    body: { username, credentialRequest: startLoginRequest },
  });
  const loginResponse = data.credentialResponse;
  const proof = await step("finishLogin", { clientLoginState, loginResponse, password });
  return { login: data.login, proof };
}

/** The export key of the account's password, without a new session. */
export async function exportKey(credentials: Credentials): Promise<string> {
  const { proof } = await withOpaque((step) => prove(step, credentials));
  if (!proof) throw new ApiError(400, { error: "The password is wrong.", code: "WRONG_PASSWORD" });
  return proof.exportKey;
}

/**
 * Signs in with OPAQUE: the server's answer opens only with the right password, so a wrong one
 * ends here. While the server moves to a new setup, the sign-in also registers the same password
 * under it (`rekey`); a failure there leaves the sign-in as it is.
 */
export async function login({ username, password }: Credentials): Promise<SignInResponse> {
  return withOpaque(async (step) => {
    const { login, proof } = await prove(step, { username, password });
    if (!proof) throw new ApiError(401, { error: WRONG_PASSWORD, code: "INVALID_CREDENTIALS" });
    const { data } = await apiFetch(API.auth.opaqueLoginFinish, signInBodySchema, {
      ...POST,
      body: { login, credentialFinalization: proof.finishLoginRequest },
    });
    const next =
      data.rekey && (await rekey(step, data.rekey, data.token, password).catch(() => undefined));
    if (isNative()) exportKeys = { current: proof.exportKey, next: next || undefined };
    return data;
  });
}

async function rekey(step: Step, grant: string, token: string, password: string): Promise<string> {
  const { registration, registrationRecord, exportKey } = await newRecord(
    step,
    password,
    (registrationRequest) =>
      apiFetch(API.auth.opaqueRekeyStart, opaqueRegisterStartBodySchema, {
        ...POST,
        token,
        body: { rekey: grant, registrationRequest },
      })
  );
  const body = { registration, registrationRecord };
  await apiRequest(API.auth.opaqueRekeyFinish, { ...POST, token, body });
  return exportKey;
}

/** The two client steps of a new password around the server's answer from `start`. */
async function newRecord<T extends { registrationResponse: string }>(
  step: Step,
  password: string,
  start: (registrationRequest: string) => Promise<{ data: T }>
): Promise<T & { registrationRecord: string; exportKey: string }> {
  const client = await step("startRegistration", { password });
  const { data } = await start(client.registrationRequest);
  const { registrationRecord, exportKey } = await step("finishRegistration", {
    clientRegistrationState: client.clientRegistrationState,
    registrationResponse: data.registrationResponse,
    password,
  });
  return { ...data, registrationRecord, exportKey };
}

/** The register form, with the setup token for the first account. */
export type NewAccount = Credentials & { displayName: string; setupToken?: string };

/** Creates an account and signs it in. */
export async function register(account: NewAccount): Promise<SignInResponse> {
  const { username, password, displayName, setupToken } = account;
  return withOpaque(async (step) => {
    const { registration, registrationRecord } = await newRecord(
      step,
      password,
      (registrationRequest) =>
        apiFetch(API.auth.opaqueRegisterStart, opaqueRegisterStartBodySchema, {
          ...POST,
          body: { username, registrationRequest },
        })
    );
    const body = { registration, displayName, setupToken, registrationRecord };
    const path = API.auth.opaqueRegisterFinish;
    return (await apiFetch(path, signInBodySchema, { ...POST, body })).data;
  });
}

/**
 * Sets the password of an invited or reset account with the enrollment from its link, then signs
 * it in.
 */
export async function enroll(input: {
  enrollment: string;
  password: string;
}): Promise<SignInResponse> {
  const { enrollment, password } = input;
  const username = await withOpaque(async (step) => {
    const started = await newRecord(step, password, (registrationRequest) =>
      apiFetch(API.auth.opaqueEnrollStart, opaqueEnrollStartBodySchema, {
        ...POST,
        body: { enrollment, registrationRequest },
      })
    );
    const { registration, registrationRecord } = started;
    const body = { registration, registrationRecord };
    await apiRequest(API.auth.opaqueEnrollFinish, { ...POST, body });
    return started.username;
  });
  return login({ username, password });
}

/** `POST /auth/logout`: revokes the current session on the server. */
export async function logout(): Promise<void> {
  await apiRequest(API.auth.logout, { method: "POST" });
}

/** `PATCH /auth/me`: the caller's display name. */
export async function updateProfile(body: UpdateProfileRequest): Promise<UserResponse> {
  return (await apiFetch(API.auth.me, userBodySchema, { method: "PATCH", body })).data;
}

/**
 * Proves the current password and sets the new one. The server signs out every other session of
 * the account; this one stays signed in. Answers the export key of the new password.
 */
export async function changePassword(input: { current: string; new: string }): Promise<string> {
  return withOpaque(async (step) => {
    const proof = await step("startLogin", { password: input.current });
    const fresh = await step("startRegistration", { password: input.new });
    const { data } = await apiFetch(API.auth.opaquePasswordStart, opaquePasswordStartBodySchema, {
      ...POST,
      body: {
        credentialRequest: proof.startLoginRequest,
        registrationRequest: fresh.registrationRequest,
      },
    });
    const proven = await step("finishLogin", {
      clientLoginState: proof.clientLoginState,
      loginResponse: data.credentialResponse,
      password: input.current,
    });
    if (!proven) {
      const error = "The current password is wrong.";
      throw new ApiError(400, { error, code: "VALIDATION_ERROR", field: "current" });
    }
    const { registrationRecord, exportKey } = await step("finishRegistration", {
      clientRegistrationState: fresh.clientRegistrationState,
      registrationResponse: data.registrationResponse,
      password: input.new,
    });
    await apiRequest(API.auth.opaquePasswordFinish, {
      ...POST,
      body: {
        change: data.change,
        credentialFinalization: proven.finishLoginRequest,
        registrationRecord,
      },
    });
    return exportKey;
  });
}

/** `GET /auth/sessions`: the caller's signed-in devices; `current` marks this one. */
export async function fetchSessions(signal?: AbortSignal): Promise<SessionResponse[]> {
  return (await apiFetch(API.auth.sessions, sessionListBodySchema, { signal })).items;
}

/** `DELETE /auth/sessions/{id}`: signs one device out. */
export async function revokeSession(sessionId: string): Promise<void> {
  await apiRequest(API.auth.session(sessionId), { method: "DELETE" });
}

/** `POST /auth/sessions/revoke-others`: signs every other device out. */
export async function revokeOtherSessions(): Promise<void> {
  await apiRequest(API.auth.revokeOtherSessions, { method: "POST" });
}
