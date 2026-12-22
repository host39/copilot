// What the Linux and Android apps answer themselves (`packages/device`), beside `/api`.

import { type AppStatus, appBodySchema } from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

export async function fetchApp(): Promise<AppStatus> {
  return (await apiFetch(API.app, appBodySchema, { root: true })).data;
}

/** Connects the app to the server at `url`, once it answers as a Copilot server. */
export async function connectApp(server: string): Promise<void> {
  await apiRequest(API.app, { root: true, method: "PUT", body: { server } });
}
