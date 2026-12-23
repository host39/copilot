// How fast, costly, and reliable the caller's answers were (`/statistics`).

import {
  type StatisticsQuery,
  type StatisticsResponse,
  statisticsBodySchema,
} from "@copilot/contracts";
import { apiFetch } from "@web/api/client";
import API from "@web/api/endpoints";

/** `GET /statistics`: sums over the answers of the last `query.days`. */
export async function fetchStatistics(
  query: StatisticsQuery,
  signal?: AbortSignal
): Promise<StatisticsResponse> {
  return (await apiFetch(API.statistics, statisticsBodySchema, { query, signal })).data;
}
