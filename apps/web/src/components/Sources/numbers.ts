// The numbers of an answer's sources inside its Markdown. A group of references becomes a mark of
// private characters, which Markdown leaves alone, and a rehype plugin turns the mark into an
// element that Markdown itself never makes.

import type { AnswerSource } from "@copilot/contracts";
import { replaceReferences } from "@web/components/Chat/references";

const START = "\uE000";
const END = "\uE001";
const MARKS = /\uE000[\d,]+\uE001/g;

/** The element of a group of numbers; its `title` holds the places in the list of sources. */
export const NUMBERS_TAG = "cite";

/** The text with a mark for each group of references. */
export function marked(text: string, sources: AnswerSource[]): string {
  const clean = text.replaceAll(START, "").replaceAll(END, "");
  return replaceReferences(clean, sources, (places) => `${START}${places.join(",")}${END}`);
}

/** The places a [`NUMBERS_TAG`] element names. */
export function placesOf(title: string | undefined): number[] {
  return (title ?? "").split(",").filter(Boolean).map(Number);
}

type Node = {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, string>;
  children?: Node[];
};

/** The text of one node with its marks as elements. */
function split(value: string): Node[] {
  const nodes: Node[] = [];
  let from = 0;
  for (const match of value.matchAll(MARKS)) {
    if (match.index > from) nodes.push({ type: "text", value: value.slice(from, match.index) });
    const title = match[0].slice(1, -1);
    nodes.push({ type: "element", tagName: NUMBERS_TAG, properties: { title }, children: [] });
    from = match.index + match[0].length;
  }
  if (from < value.length) nodes.push({ type: "text", value: value.slice(from) });
  return nodes;
}

/** The rehype plugin. Code shows no numbers: it is copied as it stands. */
export function rehypeNumbers() {
  const visit = (node: Node, code: boolean) => {
    node.children = node.children?.flatMap((child) => {
      if (child.type !== "text" || !child.value?.includes(START)) {
        visit(child, code || child.tagName === "code");
        return [child];
      }
      if (code) return [{ ...child, value: child.value.replace(MARKS, "") }];
      return split(child.value);
    });
  };
  return (tree: Node) => visit(tree, false);
}
