// End-to-end encryption of the account. The Linux and Android apps hold the key
// (`packages/device`); the web only learns from the server that an account is encrypted.

import {
  type AppEncryption,
  appEncryptionBodySchema,
  type BackgroundModels,
  type BackgroundModelsResponse,
  backgroundModelsBodySchema,
  type ConnectionRequest,
  type ConnectionResponse,
  connectionListBodySchema,
  encryptionBodySchema,
  type NewKeyRequest,
  recoveryKeyBodySchema,
  type UnlockWayKind,
} from "@copilot/contracts";
import { apiFetch, apiRequest, type RequestOptions } from "@web/api/client";
import API from "@web/api/endpoints";
import { isNative } from "@web/config";

/** Where the apps for Linux and Android are. */
export const RELEASES = "https://github.com/host39/copilot/releases";

/** On the web, an account is either not encrypted or `locked` for good. */
export async function fetchEncryption(signal?: AbortSignal): Promise<AppEncryption> {
  if (isNative()) {
    const options = { root: true, signal };
    return (await apiFetch(API.appEncryption, appEncryptionBodySchema, options)).data;
  }
  const { data } = await apiFetch(API.encryption, encryptionBodySchema, { signal });
  const state = data.kid ? "locked" : "off";
  return { state, elsewhere: false, problem: null, unsent: 0, remembered: false, ways: [] };
}

async function change(
  method: RequestOptions["method"],
  path: string,
  body: unknown = {}
): Promise<void> {
  await apiRequest(path, { root: true, method, body });
}

export async function newRecoveryKey(): Promise<string> {
  const options = { root: true, method: "POST", body: {} } as const;
  const { data } = await apiFetch(API.appRecoveryKey, recoveryKeyBodySchema, options);
  return data.recoveryKey;
}

export const turnOn = (body: NewKeyRequest) => change("POST", API.appEncryption, body);
export const turnOff = () => change("DELETE", API.appEncryption);
export const replaceKey = (body: NewKeyRequest) => change("PUT", API.appKey, body);
export const takeOver = () => change("POST", API.appTakeOver);
export const stayOn = () => change("POST", API.appStayOn);
export const believeOff = () => change("POST", API.appBelieveOff);

export const unlock = (kind: UnlockWayKind, secret: string) =>
  change("POST", API.appUnlock, { kind, secret });

/** Takes the place of the way of its kind. */
export const addWay = (kind: UnlockWayKind, secret: string) =>
  change("PUT", API.appWays, { kind, secret });

export const removeWay = (wayId: string) => change("DELETE", API.appWay(wayId));

/** The account's own connections to AI providers, which only an encrypted account has. */
export async function fetchConnections(signal?: AbortSignal): Promise<ConnectionResponse[]> {
  const options = { root: true, signal };
  return (await apiFetch(API.appConnections, connectionListBodySchema, options)).items;
}

/** Adds a connection, or replaces the one with `connectionId`. */
export const saveConnection = (body: ConnectionRequest, connectionId?: string) =>
  connectionId
    ? change("PUT", API.appConnection(connectionId), body)
    : change("POST", API.appConnections, body);

export const deleteConnection = (connectionId: string) =>
  change("DELETE", API.appConnection(connectionId));

/** The models that work on the account's documents, and how far this device is with them. */
export async function fetchBackgroundModels(
  signal?: AbortSignal
): Promise<BackgroundModelsResponse> {
  const options = { root: true, signal };
  return (await apiFetch(API.appBackgroundModels, backgroundModelsBodySchema, options)).data;
}

export const saveBackgroundModels = (body: BackgroundModels) =>
  change("PUT", API.appBackgroundModels, body);
