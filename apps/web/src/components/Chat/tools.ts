// The tools menu's rules: which tool servers and built-in tools a chat uses (the project's, with
// the chat's own choices on top), what a change stores, and when the tools button warns. Pure
// functions, so tests check every rule without a browser.

import type {
  BuiltinTool,
  Capabilities,
  ProjectResponse,
  SharedToolServerResponse,
  ToolOverride,
  ToolServerResponse,
} from "@copilot/contracts";
import { needsSetup } from "@web/routes/settings/tool-server/sign-in";

/** A tool server row of the menu. */
export type ServerRow = {
  id: string;
  name: string;
  on: boolean;
  /** The project turns it on for its chats ("from project"). */
  fromProject: boolean;
  /** Its tool list changed: every call asks until it is reviewed in Settings. */
  review: boolean;
  /** Another user's server shared with the caller. */
  shared?: true;
  /** A shared server that needs the caller's own credentials or sign-in first. */
  setup?: true;
};

type ProjectTools = Pick<ProjectResponse, "toolServerIds" | "builtinTools">;

/**
 * The servers the menu lists (turned on in Settings), each on when the project turns it on and
 * the chat does not turn it off, or the chat turns it on.
 */
export function serverRows(
  servers: ToolServerResponse[] | undefined,
  project: ProjectTools | null | undefined,
  overrides: ToolOverride[],
  shared: SharedToolServerResponse[] = []
): ServerRow[] {
  const fromProject = new Set(project?.toolServerIds ?? []);
  const chosen = new Map(overrides.map((item) => [item.serverId, item.enabled]));
  const base = (item: { id: string; name: string }) => ({
    id: item.id,
    name: item.name,
    on: chosen.get(item.id) ?? fromProject.has(item.id),
    fromProject: fromProject.has(item.id),
  });
  const own = (servers ?? [])
    .filter((server) => server.enabled)
    .map((server) => ({
      ...base(server),
      review: server.reviewRequired,
      ...(server.shared ? { shared: true as const } : {}),
    }));
  // What a regular user is given has no tool list review of its own: the administrator's counts.
  const given = shared
    .filter((server) => server.enabled)
    .map((server) => ({
      ...base(server),
      review: false,
      shared: true as const,
      ...(needsSetup(server) ? { setup: true as const } : {}),
    }));
  return [...own, ...given];
}

/**
 * The chat's overrides after turning `serverId` on or off: an override only where the chat
 * differs from its project, so following the project again stores nothing.
 */
export function setServer(
  project: ProjectTools | null | undefined,
  overrides: ToolOverride[],
  serverId: string,
  on: boolean
): ToolOverride[] {
  const rest = overrides.filter((item) => item.serverId !== serverId);
  const inherited = project?.toolServerIds.includes(serverId) ?? false;
  return inherited === on ? rest : [...rest, { serverId, enabled: on }];
}

/** The built-in tools the assistant may offer, as the tools menu and a project list them. */
export const BUILTIN: { name: BuiltinTool; label: string; hint: string }[] = [
  {
    name: "files",
    label: "Files",
    hint: "Lets the assistant write a text file, such as Markdown, CSV, or code, for you to download.",
  },
  {
    name: "schedules",
    label: "Schedules",
    hint: "Lets the assistant schedule prompts, list them, and cancel them. Scheduling and cancelling always ask first.",
  },
];

/** What a chat outside a project uses until it chooses for itself, as the server decides. */
const DEFAULT_BUILTIN: BuiltinTool[] = ["files"];

/** The built-in tools a chat uses: its own list, else its project's (`null` follows the project). */
export function builtinOn(
  own: BuiltinTool[] | null,
  project: ProjectTools | null | undefined
): BuiltinTool[] {
  return own ?? project?.builtinTools ?? DEFAULT_BUILTIN;
}

/** The chat's built-in tools after turning `tool` on or off. */
export function setBuiltin(current: BuiltinTool[], tool: BuiltinTool, on: boolean): BuiltinTool[] {
  const rest = current.filter((item) => item !== tool);
  return on ? [...rest, tool] : rest;
}

/** The tools button warns when tools are on but the model cannot call them. */
export function toolsWarning(
  on: boolean,
  capabilities: Pick<Capabilities, "tools"> | null | undefined
): boolean {
  return on && capabilities !== null && capabilities !== undefined && !capabilities.tools;
}

/** The line above the composer while the tools button warns. */
export const TOOLS_OFF_NOTE = "Tools are off for this model: it cannot call them.";
