// References to passages in an answer's text (`[[1a2b3c4d:14]]`), which the server lists in the
// answer's `details.sources`.

const REFERENCES = /[ \t]*\[\[[0-9a-f]{8}:\d+(?:\s*,\s*[0-9a-f]{8}:\d+)*\]\]/g;
/** One that is still being written at the end of the text. */
const UNFINISHED = /[ \t]*\[(?:\[[0-9a-f:, \d]*\]?)?$/;

/** The text without its references; `writing` also leaves out one that has only begun. */
export function withoutReferences(text: string, writing: boolean): string {
  const whole = text.replace(REFERENCES, "");
  return writing ? whole.replace(UNFINISHED, "") : whole;
}
