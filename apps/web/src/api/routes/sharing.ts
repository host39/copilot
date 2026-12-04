// Shared connections and tool servers. Regular users read what is shared with them (`/shared/*`)
// and keep their own credentials for it, which only they can read; administrators manage who may
// use what (`/providers/{id}/access`, `/tool-servers/{id}/access`, `/users/{id}/access`).

import {
  type Credentials,
  type OAuthConfirmRequest,
  type OAuthStartRequest,
  type OAuthStartResponse,
  oauthStartBodySchema,
  type ProviderAccessRequest,
  type ProviderAccessResponse,
  providerAccessBodySchema,
  type SharedProviderResponse,
  type SharedToolServerResponse,
  sharedProviderListBodySchema,
  sharedToolServerBodySchema,
  sharedToolServerListBodySchema,
  type ToolServerAccessRequest,
  type ToolServerAccessResponse,
  type ToolServerResponse,
  toolServerAccessBodySchema,
  type UserAccessRequest,
  type UserAccessResponse,
  userAccessBodySchema,
} from "@copilot/contracts";
import { ApiError, apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";
import { confirmSignIn, fetchToolServer } from "@web/api/routes/tool-servers";

/** `GET /shared/providers`: the connections shared with the caller, with their granted models. */
export async function fetchSharedProviders(
  signal?: AbortSignal
): Promise<SharedProviderResponse[]> {
  return (await apiFetch(API.sharedProviders, sharedProviderListBodySchema, { signal })).items;
}

/** `GET /shared/tool-servers`: the tool servers shared with the caller. */
export async function fetchSharedToolServers(
  signal?: AbortSignal
): Promise<SharedToolServerResponse[]> {
  return (await apiFetch(API.sharedToolServers, sharedToolServerListBodySchema, { signal })).items;
}

/** `GET /shared/tool-servers/{id}`: one, with its tools and the caller's own credential state. */
export async function fetchSharedToolServer(
  serverId: string,
  signal?: AbortSignal
): Promise<SharedToolServerResponse> {
  return (await apiFetch(API.sharedToolServer(serverId), sharedToolServerBodySchema, { signal }))
    .data;
}

/** `PUT /shared/tool-servers/{id}/credentials`: the caller's own token and headers, sealed for them. */
export async function setOwnCredentials(
  serverId: string,
  body: Credentials
): Promise<SharedToolServerResponse> {
  return (
    await apiFetch(API.sharedCredentials(serverId), sharedToolServerBodySchema, {
      method: "PUT",
      body,
    })
  ).data;
}

/** `DELETE /shared/tool-servers/{id}/credentials`: forgets the caller's own token and headers. */
export async function clearOwnCredentials(serverId: string): Promise<void> {
  await apiRequest(API.sharedCredentials(serverId), { method: "DELETE" });
}

/** `POST /shared/tool-servers/{id}/oauth/start`: the caller signs in with their own account. */
export async function startOwnSignIn(
  serverId: string,
  linkState?: string
): Promise<OAuthStartResponse> {
  const body: OAuthStartRequest | undefined = linkState ? { linkState } : undefined;
  return (
    await apiFetch(API.sharedSignIn(serverId), oauthStartBodySchema, { method: "POST", body })
  ).data;
}

/** `POST /shared/tool-servers/{id}/oauth/confirm`: finishes the caller's own sign-in. */
export async function confirmOwnSignIn(
  serverId: string,
  code: string
): Promise<SharedToolServerResponse> {
  const body: OAuthConfirmRequest = { code };
  return (
    await apiFetch(API.sharedConfirm(serverId), sharedToolServerBodySchema, {
      method: "POST",
      body,
    })
  ).data;
}

/** `DELETE /shared/tool-servers/{id}/oauth`: forgets the caller's own sign-in. */
export async function signOutOwn(serverId: string): Promise<SharedToolServerResponse> {
  return (
    await apiFetch(API.sharedSignOut(serverId), sharedToolServerBodySchema, { method: "DELETE" })
  ).data;
}

/** `GET /providers/{id}/access` (administrators). */
export async function fetchProviderAccess(
  providerId: string,
  signal?: AbortSignal
): Promise<ProviderAccessResponse> {
  return (await apiFetch(API.providerAccess(providerId), providerAccessBodySchema, { signal }))
    .data;
}

/** `PUT /providers/{id}/access`: shares, changes grants, or unshares (`audience` `null`). */
export async function saveProviderAccess(
  providerId: string,
  body: ProviderAccessRequest
): Promise<ProviderAccessResponse> {
  return (
    await apiFetch(API.providerAccess(providerId), providerAccessBodySchema, {
      method: "PUT",
      body,
    })
  ).data;
}

/** `GET /tool-servers/{id}/access` (administrators). */
export async function fetchToolServerAccess(
  serverId: string,
  signal?: AbortSignal
): Promise<ToolServerAccessResponse> {
  return (await apiFetch(API.toolServerAccess(serverId), toolServerAccessBodySchema, { signal }))
    .data;
}

/** `PUT /tool-servers/{id}/access`: shares, changes grants or credentials, or unshares. */
export async function saveToolServerAccess(
  serverId: string,
  body: ToolServerAccessRequest
): Promise<ToolServerAccessResponse> {
  return (
    await apiFetch(API.toolServerAccess(serverId), toolServerAccessBodySchema, {
      method: "PUT",
      body,
    })
  ).data;
}

/** `GET /users/{id}/access` (administrators): what the user is granted. */
export async function fetchUserAccess(
  userId: string,
  signal?: AbortSignal
): Promise<UserAccessResponse> {
  return (await apiFetch(API.userAccess(userId), userAccessBodySchema, { signal })).data;
}

/** `PUT /users/{id}/access`: replaces everything the user is granted. */
export async function saveUserAccess(
  userId: string,
  body: UserAccessRequest
): Promise<UserAccessResponse> {
  return (await apiFetch(API.userAccess(userId), userAccessBodySchema, { method: "PUT", body }))
    .data;
}

/** What a finished sign-in answers: the server as a manager sees it, or as a user it is shared with. */
export type Confirmed = ToolServerResponse | SharedToolServerResponse;

/**
 * Finishes a sign-in without knowing the caller's role (the page the browser returns to, and the
 * apps' links): managers confirm on the server's own route, which answers `403` to everyone a
 * server is merely shared with, and those confirm on theirs.
 */
export async function confirmAnySignIn(serverId: string, code: string): Promise<Confirmed> {
  try {
    return await confirmSignIn(serverId, code);
  } catch (error) {
    if (error instanceof ApiError && error.status === 403) return confirmOwnSignIn(serverId, code);
    throw error;
  }
}

/**
 * Reads the server the caller signs in to, as a manager or else as a user it is shared with;
 * a `404` (no such server for them) passes through.
 */
export async function fetchAnyToolServer(serverId: string): Promise<Confirmed> {
  try {
    return await fetchToolServer(serverId);
  } catch (error) {
    if (error instanceof ApiError && error.status === 403) return fetchSharedToolServer(serverId);
    throw error;
  }
}
