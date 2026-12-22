// References to passages in an answer's text (`[[1a2b3c4d:14]]`), which the server lists in the
// answer's `details.sources` once it checked them.

import type { AnswerSource } from "@copilot/contracts";

const REFERENCES = /([ \t]*)\[\[([0-9a-f]{8}:\d+(?:\s*,\s*[0-9a-f]{8}:\d+)*)\]\]/g;
/** One that is still being written at the end of the text. */
const UNFINISHED = /[ \t]*\[(?:\[[0-9a-f:, \d]*\]?)?$/;

/** The text without its references; `writing` also leaves out one that has only begun. */
export function withoutReferences(text: string, writing: boolean): string {
  const whole = text.replace(REFERENCES, "");
  return writing ? whole.replace(UNFINISHED, "") : whole;
}

/**
 * The text with each group of references as `write` puts it, given the space before the group and
 * the places in `sources` it names; a reference the server did not list is left out.
 */
export function replaceReferences(
  text: string,
  sources: AnswerSource[],
  write: (places: number[], space: string) => string
): string {
  return text.replace(REFERENCES, (_, space: string, group: string) => {
    const places = group
      .split(",")
      .map((name) => sources.findIndex((source) => source.reference === name.trim()))
      .filter((place) => place >= 0);
    return places.length > 0 ? write([...new Set(places)], space) : "";
  });
}

/** Where in its file a source stands: "page 2", with "scan" when a model read it, or the heading
 * of a Word file. */
export function sourcePlace(
  source: Pick<AnswerSource, "page" | "heading" | "scanned">
): string | null {
  if (source.page === null) return source.heading;
  return source.scanned ? `page ${source.page}, scan` : `page ${source.page}`;
}

/** The text to copy, which names each source: "Closes at 80 (manual.pdf, page 2)." */
export function withSourceNames(text: string, sources: AnswerSource[]): string {
  const name = (source: AnswerSource) =>
    [source.name, sourcePlace(source)].filter(Boolean).join(", ");
  return replaceReferences(text, sources, (places) => {
    const names = sources.filter((_, place) => places.includes(place)).map(name);
    return ` (${[...new Set(names)].join("; ")})`;
  });
}
