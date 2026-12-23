// What the plugin screens share: the types in words, the plugins of every source as one list, and
// what an installed one came from.

import type {
  PluginListing,
  PluginRef,
  PluginSourceResponse,
  PluginSummary,
  PluginType,
} from "@copilot/contracts";
import { useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";

export const TYPE_LABELS: Record<PluginType, string> = {
  skill: "Skill",
  rule: "Rule",
  workflow: "Workflow",
  mcp: "MCP Server",
  wasm: "On Your Device",
};

/** What installing one does, by type. */
export const TYPE_EFFECTS: Record<PluginType, string> = {
  skill: "The model reads this text when a task calls for it.",
  rule: "The model gets this text with every message.",
  workflow: "The model reads these steps when a task calls for them, and follows them in order.",
  mcp: "Adds this server to your tool servers. Its tools ask before they run.",
  wasm: "Runs on your devices as a tool server. Its tools ask before they run.",
};

/** A repository's address as people read it: `owner/name` on GitHub, with its ref. */
export function refLabel(ref: PluginRef): string {
  const name = ref.url.replace(/^https:\/\/(github\.com\/)?/, "").replace(/\/+$/, "");
  return ref.ref ? `${name} at ${ref.ref}` : name;
}

const same = (left: PluginRef, right: PluginRef) =>
  left.url === right.url && (left.ref ?? null) === (right.ref ?? null);

/** One plugin a source offers. */
export type Offer = {
  id: string;
  sourceId: string;
  repository: PluginRef;
  /** The repository's name. */
  from: string;
  plugin: PluginListing;
  /** The installed copy, if any. */
  installed: PluginSummary | undefined;
};

/** Every plugin of every source; a repository two sources list counts once. */
export function offers(sources: PluginSourceResponse[], installed: PluginSummary[]): Offer[] {
  const all = new Map<string, Offer>();
  for (const source of sources) {
    for (const catalog of source.catalogs) {
      for (const plugin of catalog.plugins) {
        // Not offered until the review shows its hosts and tools, and a device can run it (#82).
        if (plugin.type === "wasm") continue;
        const id = `${catalog.repository.url} ${catalog.repository.ref ?? ""} ${plugin.key}`;
        if (all.has(id)) continue;
        all.set(id, {
          id,
          sourceId: source.id,
          repository: catalog.repository,
          from: catalog.name,
          plugin,
          installed: installed.find(
            (item) => same(item.repository, catalog.repository) && item.plugin.key === plugin.key
          ),
        });
      }
    }
  }
  return [...all.values()];
}

/** The offers of a type (`any` for all) whose name, description, or repository has every word. */
export function filterOffers(list: Offer[], text: string, type: PluginType | "any"): Offer[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((offer) => {
    if (type !== "any" && offer.plugin.type !== type) return false;
    const content = `${offer.plugin.name} ${offer.plugin.description} ${offer.from}`.toLowerCase();
    return words.every((word) => content.includes(word));
  });
}

/** What a source reported as wrong: its own file's problem, then its repositories'. */
export function sourceProblems(source: PluginSourceResponse): string[] {
  return [
    ...(source.error ? [source.error] : []),
    ...source.catalogs.flatMap((catalog) =>
      catalog.errors.map((error) => `${catalog.name}: ${error}`)
    ),
  ];
}

/** Refreshes what a change of plugins shows in: the lists, each project's, and tool servers. */
export function usePluginsChanged() {
  const client = useQueryClient();
  return () => {
    for (const queryKey of [keys.plugins, keys.pluginSources, keys.projects, keys.toolServers]) {
      void client.invalidateQueries({ queryKey });
    }
  };
}
