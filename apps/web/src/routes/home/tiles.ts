// The cards of the home screen: which ones show and in what order. Each device keeps its own.

import { readItem, writeItem } from "@web/storage";

export type TileName = "waiting" | "schedules" | "chats" | "assistants";

export const TILE_LABELS: Record<TileName, string> = {
  waiting: "Waiting on You",
  schedules: "Next Scheduled Runs",
  chats: "Recent Chats",
  assistants: "Assistants and Agents",
};

export type TileChoice = { name: TileName; shown: boolean };

const TILES_KEY = "copilot.home.tiles";

const DEFAULTS: TileChoice[] = (Object.keys(TILE_LABELS) as TileName[]).map((name) => ({
  name,
  shown: true,
}));

/** The stored choice as text (`-` marks a hidden card); cards it does not name come last. */
export function readTiles(text = readItem(TILES_KEY)): TileChoice[] {
  const stored = (text ?? "").split(",").flatMap((item) => {
    const name = item.replace(/^-/, "");
    return name in TILE_LABELS ? [{ name: name as TileName, shown: !item.startsWith("-") }] : [];
  });
  return [
    ...stored,
    ...DEFAULTS.filter((item) => !stored.some((choice) => choice.name === item.name)),
  ];
}

export function tilesText(tiles: TileChoice[]): string {
  return tiles.map((item) => `${item.shown ? "" : "-"}${item.name}`).join(",");
}

export function saveTiles(tiles: TileChoice[]): void {
  writeItem(TILES_KEY, tilesText(tiles));
}

/** `tiles` with the one at `index` moved `step` places, or unchanged at an end. */
export function moveTile(tiles: TileChoice[], index: number, step: 1 | -1): TileChoice[] {
  const next = [...tiles];
  const [item] = next.splice(index, 1);
  const to = index + step;
  if (!item || to < 0 || to >= tiles.length) return tiles;
  next.splice(to, 0, item);
  return next;
}
