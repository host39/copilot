// LiteLLM tags (`x-litellm-tags`): the client's copy of core's rule (`shared::tags`), with the
// server's messages, and how a chat's three-way choice maps to the API's `tags`. A connection has
// default tags; a chat uses them (`null`), sends its own list, or sends none (`[]`).

/** At most this many tags per connection or chat (core's `TAGS_MAX`). */
export const TAGS_MAX = 16;
/** The longest tag, in characters (core's `TAG_MAX_CHARS`). */
export const TAG_MAX_CHARS = 64;

/** ASCII letters, digits, `-`, `_`, `.`, `:`, and `/`, so a comma never splits a tag. */
const TAG = /^[A-Za-z0-9_.:/-]+$/;

/** Why one tag (already trimmed) is refused, with the server's message, or `null`. */
export function tagProblem(tag: string): string | null {
  if (tag === "") return "Tags may not be empty.";
  if (Array.from(tag).length > TAG_MAX_CHARS) {
    return `Tags may be at most ${TAG_MAX_CHARS} characters long.`;
  }
  if (!TAG.test(tag)) {
    return `The tag "${tag}" may contain only ASCII letters, digits, and - _ . : /.`;
  }
  return null;
}

/** Tags checked as the server checks them, or the first problem. */
export type Checked = { tags: string[]; problem: null } | { tags: null; problem: string };

/**
 * Checks tags as core's `Tags::parse` does: each is trimmed and checked, a repeat (compared
 * case-sensitively) is kept once in its first place, and the list holds at most [`TAGS_MAX`].
 */
export function checkTags(input: readonly string[]): Checked {
  const tags: string[] = [];
  for (const raw of input) {
    const tag = raw.trim();
    const problem = tagProblem(tag);
    if (problem) return { tags: null, problem };
    if (!tags.includes(tag)) tags.push(tag);
  }
  if (tags.length > TAGS_MAX) return { tags: null, problem: `Enter at most ${TAGS_MAX} tags.` };
  return { tags, problem: null };
}

/**
 * The list after the user typed `text` into the tag field (Enter, a comma, or a paste of several
 * separated by commas): empty pieces are skipped, and the result follows [`checkTags`].
 */
export function addTags(list: readonly string[], text: string): Checked {
  const pieces = text
    .split(",")
    .map((piece) => piece.trim())
    .filter((piece) => piece !== "");
  return checkTags([...list, ...pieces]);
}

/** A chat's choice: the connection's tags, its own list, or none. */
export type TagMode = "connection" | "own" | "none";

/** The choice a chat's `tags` stands for: `null` the connection's, `[]` none, else its own. */
export function tagMode(tags: readonly string[] | null | undefined): TagMode {
  if (tags === null || tags === undefined) return "connection";
  return tags.length === 0 ? "none" : "own";
}

/**
 * The chat's `tags` for a choice: `null` uses the connection's, `[]` sends none, and its own
 * `list` (an empty one sends none, as `[]` does).
 */
export function tagsValue(mode: TagMode, list: readonly string[]): string[] | null {
  if (mode === "connection") return null;
  if (mode === "none") return [];
  return [...list];
}

/** The connection's tags in a line ("restricted, team-a"), or "none set". */
export function tagsLine(tags: readonly string[] | null | undefined): string {
  return tags && tags.length > 0 ? tags.join(", ") : "none set";
}
