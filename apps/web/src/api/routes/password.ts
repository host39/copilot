// Signing in, new accounts and new passwords. Passwords never leave the device: each takes two
// round trips of OPAQUE messages. Only the screens that ask for a password load this.

import {
  bindToServer,
  isMfaChallenge,
  mfaChallengeBodySchema,
  opaqueEnrollStartBodySchema,
  opaqueLoginStartBodySchema,
  opaquePasswordStartBodySchema,
  opaqueRegisterStartBodySchema,
  type SignInResponse,
  signInBodySchema,
} from "@copilot/contracts";
import { ApiError, apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";
import { readDevice, saveDevice } from "@web/auth/device";
import { keepExportKeys } from "@web/auth/export-keys";
import { type Step, withOpaque } from "@web/auth/opaque/client";
import { isNative, serverOrigin } from "@web/config";

/** The sign-in form. */
export type Credentials = { username: string; password: string };

const POST = { method: "POST" } as const;

const WRONG_PASSWORD = "Invalid username or password.";

/** Shows the server that the password was proven to it, so no other server can pass it on. */
const proveTo = (sessionKey: string) => bindToServer(serverOrigin(), sessionKey);

/** The two client steps that prove a password to the server. */
async function prove(step: Step, { username, password }: Credentials) {
  const { clientLoginState, startLoginRequest } = await step("startLogin", { password });
  const { data } = await apiFetch(API.auth.opaqueLoginStart, opaqueLoginStartBodySchema, {
    ...POST,
    body: { username, credentialRequest: startLoginRequest, device: readDevice(username) },
  });
  const loginResponse = data.credentialResponse;
  const proof = await step("finishLogin", { clientLoginState, loginResponse, password });
  if (!proof) return;
  return {
    exportKey: proof.exportKey,
    body: {
      login: data.login,
      credentialFinalization: proof.finishLoginRequest,
      serverProof: await proveTo(proof.sessionKey),
    },
  };
}

/**
 * Finish the password proof so RSAuth clears the failed attempt it counted at the start.
 * A second-factor challenge creates no session. Otherwise end just the temporary session.
 */
export async function exportKey(credentials: Credentials): Promise<string> {
  const proof = await withOpaque((step) => prove(step, credentials));
  if (!proof) throw new ApiError(400, { error: "The password is wrong.", code: "WRONG_PASSWORD" });
  const { data } = await apiFetch(
    API.auth.opaqueLoginFinish,
    signInBodySchema.or(mfaChallengeBodySchema),
    {
      ...POST,
      body: proof.body,
    }
  );
  if (data.device) saveDevice(credentials.username, data.device);
  if (!isMfaChallenge(data)) await apiRequest(API.auth.logout, { ...POST, token: data.token });
  return proof.exportKey;
}

/**
 * Signs in with OPAQUE: the server's answer opens only with the right password, so a wrong one
 * ends here. While the server moves to a new setup, the sign-in also registers the same password
 * under it (`rekey`); a failure there leaves the sign-in as it is.
 */
export async function login({ username, password }: Credentials): Promise<SignInResponse> {
  return withOpaque(async (step) => {
    const proof = await prove(step, { username, password });
    if (!proof) throw new ApiError(401, { error: WRONG_PASSWORD, code: "INVALID_CREDENTIALS" });
    const { data } = await apiFetch(API.auth.opaqueLoginFinish, signInBodySchema, {
      ...POST,
      body: proof.body,
    });
    if (data.device) saveDevice(username, data.device);
    const next =
      data.rekey && (await rekey(step, data.rekey, data.token, password).catch(() => undefined));
    if (isNative()) keepExportKeys({ current: proof.exportKey, next: next || undefined });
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

/**
 * Proves the current password and sets the new one. The server signs out every other session of
 * the account; this one stays signed in. Answers the export key of the new password.
 */
export async function changePassword(input: {
  username: string;
  current: string;
  new: string;
}): Promise<string> {
  return withOpaque(async (step) => {
    const proof = await step("startLogin", { password: input.current });
    const fresh = await step("startRegistration", { password: input.new });
    const { data } = await apiFetch(API.auth.opaquePasswordStart, opaquePasswordStartBodySchema, {
      ...POST,
      body: {
        credentialRequest: proof.startLoginRequest,
        registrationRequest: fresh.registrationRequest,
        device: readDevice(input.username),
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
        serverProof: await proveTo(proven.sessionKey),
        registrationRecord,
      },
    });
    return exportKey;
  });
}
