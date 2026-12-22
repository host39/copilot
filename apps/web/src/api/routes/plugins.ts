// Plugins (`/plugins`) and the marketplaces and repositories they come from (`/plugin-sources`).

import {
  type InstallPluginRequest,
  type NewPluginSourceRequest,
  type PluginResponse,
  type PluginReviewResponse,
  type PluginSourceResponse,
  type PluginSummary,
  type ProjectPluginResponse,
  pluginBodySchema,
  pluginListBodySchema,
  pluginReviewBodySchema,
  pluginSourceBodySchema,
  pluginSourceListBodySchema,
  pluginSummaryBodySchema,
  projectPluginListBodySchema,
  type ReviewPluginRequest,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /plugin-sources`: the user's marketplaces and repositories, oldest first. */
export async function fetchSources(signal?: AbortSignal): Promise<PluginSourceResponse[]> {
  return (await apiFetch(API.pluginSources, pluginSourceListBodySchema, { signal })).items;
}

/** `POST /plugin-sources`: the server reads the link now. */
export async function addSource(body: NewPluginSourceRequest): Promise<PluginSourceResponse> {
  return (await apiFetch(API.pluginSources, pluginSourceBodySchema, { method: "POST", body })).data;
}

/** `PATCH /plugin-sources/{id}`. */
export async function renameSource(sourceId: string, name: string): Promise<PluginSourceResponse> {
  return (
    await apiFetch(API.pluginSource(sourceId), pluginSourceBodySchema, {
      method: "PATCH",
      body: { name },
    })
  ).data;
}

/** `POST /plugin-sources/{id}/refresh`: reads its files again. */
export async function refreshSource(sourceId: string): Promise<PluginSourceResponse> {
  return (
    await apiFetch(API.pluginSourceRefresh(sourceId), pluginSourceBodySchema, { method: "POST" })
  ).data;
}

/** `DELETE /plugin-sources/{id}`; installed plugins stay. */
export async function deleteSource(sourceId: string): Promise<void> {
  await apiRequest(API.pluginSource(sourceId), { method: "DELETE" });
}

/** `POST /plugins/review`: everything installing a plugin adds. Nothing is installed. */
export async function reviewPlugin(body: ReviewPluginRequest): Promise<PluginReviewResponse> {
  return (await apiFetch(API.pluginReview, pluginReviewBodySchema, { method: "POST", body })).data;
}

/** `GET /plugins`: the installed ones, oldest first. */
export async function fetchPlugins(signal?: AbortSignal): Promise<PluginSummary[]> {
  return (await apiFetch(API.plugins, pluginListBodySchema, { signal })).items;
}

/** `POST /plugins`, with the digest of the review. */
export async function installPlugin(body: InstallPluginRequest): Promise<PluginSummary> {
  return (await apiFetch(API.plugins, pluginSummaryBodySchema, { method: "POST", body })).data;
}

/** `GET /plugins/{id}`: an installed plugin with its text. */
export async function fetchPlugin(pluginId: string, signal?: AbortSignal): Promise<PluginResponse> {
  return (await apiFetch(API.plugin(pluginId), pluginBodySchema, { signal })).data;
}

/** `PATCH /plugins/{id}`: whether it applies where a project does not choose. */
export async function enablePlugin(pluginId: string, enabled: boolean): Promise<PluginSummary> {
  return (
    await apiFetch(API.plugin(pluginId), pluginSummaryBodySchema, {
      method: "PATCH",
      body: { enabled },
    })
  ).data;
}

/** `DELETE /plugins/{id}`, with the tool server of an `mcp` plugin. */
export async function deletePlugin(pluginId: string): Promise<void> {
  await apiRequest(API.plugin(pluginId), { method: "DELETE" });
}

/** `GET /plugins/{id}/upgrade`: the plugin as its repository has it now. */
export async function reviewUpgrade(pluginId: string): Promise<PluginReviewResponse> {
  return (await apiFetch(API.pluginUpgrade(pluginId), pluginReviewBodySchema)).data;
}

/** `POST /plugins/{id}/upgrade`, with the digest of that review. */
export async function upgradePlugin(pluginId: string, digest: string): Promise<PluginSummary> {
  return (
    await apiFetch(API.pluginUpgrade(pluginId), pluginSummaryBodySchema, {
      method: "POST",
      body: { digest },
    })
  ).data;
}

/** `GET /projects/{id}/plugins`: the installed plugins with the project's choices. */
export async function fetchProjectPlugins(
  projectId: string,
  signal?: AbortSignal
): Promise<ProjectPluginResponse[]> {
  return (await apiFetch(API.projectPlugins(projectId), projectPluginListBodySchema, { signal }))
    .items;
}

/** `PUT /projects/{id}/plugins/{pluginId}`; `null` follows the plugin again. */
export async function chooseProjectPlugin(
  projectId: string,
  pluginId: string,
  choice: boolean | null
): Promise<ProjectPluginResponse[]> {
  return (
    await apiFetch(API.projectPlugin(projectId, pluginId), projectPluginListBodySchema, {
      method: "PUT",
      body: { choice },
    })
  ).items;
}
