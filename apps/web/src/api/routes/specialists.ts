// Specialists (`/specialists`): the projects that a chat can hand work to.

import {
  type SpecialistRequest,
  type SpecialistResponse,
  specialistBodySchema,
  specialistListBodySchema,
} from "@copilot/contracts";
import { apiFetch, apiRequest } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /specialists`, by name. */
export async function fetchSpecialists(signal?: AbortSignal): Promise<SpecialistResponse[]> {
  return (await apiFetch(API.specialists, specialistListBodySchema, { signal })).items;
}

/** `PUT /projects/{id}/specialist`: gives a project its role, or changes it. */
export async function saveSpecialist(
  projectId: string,
  body: SpecialistRequest
): Promise<SpecialistResponse> {
  return (
    await apiFetch(API.projectSpecialist(projectId), specialistBodySchema, { method: "PUT", body })
  ).data;
}

/** `DELETE /projects/{id}/specialist`: a plain project again, with an agent's private experts. */
export async function deleteSpecialist(projectId: string): Promise<void> {
  await apiRequest(API.projectSpecialist(projectId), { method: "DELETE" });
}
