// What sharing a connection or tool server asks of the server, and how the screens read the
// answers. Pure functions, so tests check every rule without a browser.

import type {
  Audience,
  CredentialMode,
  ModelGrant,
  ProviderAccessRequest,
  ToolServerAccessRequest,
  UserAccessRequest,
} from "@copilot/contracts";

/** Who may use an item: its owner alone, everyone, or the users picked for it. */
export type Share = "private" | "everyone" | "selected";

export const SHARES: { value: Share; label: string; hint: string }[] = [
  { value: "private", label: "Private", hint: "Only administrators who manage it." },
  { value: "everyone", label: "Everyone", hint: "Every user can use it." },
  { value: "selected", label: "Selected users", hint: "Only the users you choose." },
];

/** The choice an answer's audience shows (`null`: not shared). */
export function shareOf(audience: Audience | null): Share {
  return audience ?? "private";
}

/** The audience a choice sends (`null` stops sharing). */
export function audienceOf(share: Share): Audience | null {
  return share === "private" ? null : share;
}

/** Models granted per user id. */
export type Grants = Record<string, string[]>;

/** The grants of an answer, by user. */
export function toGrants(list: ModelGrant[]): Grants {
  const grants: Grants = {};
  for (const grant of list) grants[grant.userId] = [...grant.modelIds];
  return grants;
}

/** `grants` with `modelId` turned on or off for `userId`; a user left with none is dropped. */
export function toggleGrant(grants: Grants, userId: string, modelId: string, on: boolean): Grants {
  const rest = (grants[userId] ?? []).filter((id) => id !== modelId);
  const next = on ? [...rest, modelId] : rest;
  const { [userId]: _, ...others } = grants;
  return next.length > 0 ? { ...others, [userId]: next } : others;
}

/** `grants` with every one of `modelIds` on, or none, for `userId`. */
export function setGrants(grants: Grants, userId: string, modelIds: string[]): Grants {
  const { [userId]: _, ...others } = grants;
  return modelIds.length > 0 ? { ...others, [userId]: [...modelIds] } : others;
}

/**
 * The body of `PUT /providers/{id}/access`. Only "selected users" carries grants (the server
 * refuses them without an audience), and only for models of the connection (`known`).
 */
export function providerAccessBody(
  share: Share,
  grants: Grants,
  known: readonly string[]
): ProviderAccessRequest {
  if (share !== "selected") return { audience: audienceOf(share), grants: [] };
  const list: ModelGrant[] = [];
  for (const userId of Object.keys(grants).sort()) {
    const modelIds = grants[userId].filter((id) => known.includes(id)).sort();
    if (modelIds.length > 0) list.push({ userId, modelIds });
  }
  return { audience: "selected", grants: list };
}

/** The body of `PUT /tool-servers/{id}/access`; only "selected users" carries users. */
export function toolServerAccessBody(
  share: Share,
  credentials: CredentialMode,
  userIds: readonly string[]
): ToolServerAccessRequest {
  return {
    audience: audienceOf(share),
    credentials,
    userIds: share === "selected" ? [...userIds].sort() : [],
  };
}

/** Whether a choice differs from what is stored, so Save has something to save. */
export function accessChanged(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) !== JSON.stringify(b);
}

/** What one switch of the user's page shows: on, and whether the audience locks it on. */
export type Switched = { on: boolean; locked: boolean };

/**
 * A switch of the user's page: a connection shared with everyone (or a tool server shared with
 * everyone) is on and locked; otherwise it follows the user's grants.
 */
export function switchState(audience: Audience, granted: boolean): Switched {
  return audience === "everyone" ? { on: true, locked: true } : { on: granted, locked: false };
}

/**
 * The body of `PUT /users/{id}/access`: what is switched on among the models and tool servers
 * the page knows (the ones shared with selected users). Anything else is left out, because the
 * server only takes grants of shared items.
 */
export function userAccessBody(
  on: ReadonlySet<string>,
  models: readonly string[],
  servers: readonly string[]
): UserAccessRequest {
  return {
    modelIds: models.filter((id) => on.has(id)),
    toolServerIds: servers.filter((id) => on.has(id)),
  };
}
