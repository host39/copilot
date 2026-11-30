// The project icon picker: the curated emojis (each one a valid icon), the search, the pasted
// emoji's check, the arrows' moves by place on the screen, and what the grid and the field show.

import { describe, expect, test } from "@rstest/core";
import { EmojiGrid, nearest, pasteProblem } from "@web/components/EmojiPicker/EmojiPicker";
import { EMOJI_GROUPS, findEmojis } from "@web/components/EmojiPicker/emojis";
import { IconField } from "@web/components/EmojiPicker/IconField";
import { isIcon } from "@web/routes/project/forms";
import { renderToString } from "react-dom/server";

const ALL = EMOJI_GROUPS.flatMap((group) => group.emojis.map(([emoji]) => emoji));

describe("the curated emojis", () => {
  test("about 150 in the planned groups, each once, each with search words", () => {
    expect(EMOJI_GROUPS.map((group) => group.name)).toEqual([
      "Smileys",
      "People",
      "Nature",
      "Food",
      "Travel",
      "Objects",
      "Work",
      "Symbols",
    ]);
    expect(ALL.length).toBeGreaterThanOrEqual(140);
    expect(ALL.length).toBeLessThanOrEqual(200);
    expect(new Set(ALL).size).toBe(ALL.length);
    for (const group of EMOJI_GROUPS) {
      for (const [emoji, words] of group.emojis) {
        expect([emoji, words.trim().length > 0]).toEqual([emoji, true]);
        expect([emoji, words]).toEqual([emoji, words.toLowerCase()]);
      }
    }
  });

  test("every one passes the project icon rule (core's `project_icon`)", () => {
    for (const emoji of ALL) expect([emoji, isIcon(emoji)]).toEqual([emoji, true]);
  });

  test("search finds by the start of any word, every word, the group, or the emoji", () => {
    expect(findEmojis("")).toEqual(ALL);
    expect(findEmojis("heart")).toEqual(["😍", "❤️", "🧡", "💛", "💚", "💙", "💜"]);
    expect(findEmojis("red heart")).toEqual(["❤️"]);
    expect(findEmojis("ROCK")).toEqual(["🚀"]);
    expect(findEmojis("food")).toEqual(
      EMOJI_GROUPS.find((group) => group.name === "Food")?.emojis.map(([emoji]) => emoji)
    );
    expect(findEmojis("🦊")).toEqual(["🦊"]);
    expect(findEmojis("zebra")).toEqual([]);
  });

  test("a pasted icon must be one emoji", () => {
    expect(pasteProblem("")).toBe("Paste or type an emoji first.");
    expect(pasteProblem("  ")).toBe("Paste or type an emoji first.");
    expect(pasteProblem("abc")).toBe("Choose one emoji as the icon.");
    expect(pasteProblem("🦀 🦀")).toBe("Choose one emoji as the icon.");
    expect(pasteProblem(" 🦀 ")).toBeNull();
    expect(pasteProblem("👩‍👩‍👧‍👦")).toBeNull();
  });
});

describe("moving through the grid", () => {
  /** A cell of a grid with 40px squares: `column` and `row` from 0. */
  function cell(column: number, row: number): DOMRect {
    const left = column * 40;
    const top = row * 40;
    return {
      x: left,
      y: top,
      left,
      top,
      right: left + 36,
      bottom: top + 36,
      width: 36,
      height: 36,
      toJSON: () => ({}),
    };
  }

  // Two rows of three, then a group heading, then a row of one: "a b c / d e f / (gap) / g".
  const items = [
    { item: "a", rect: cell(0, 0) },
    { item: "b", rect: cell(1, 0) },
    { item: "c", rect: cell(2, 0) },
    { item: "d", rect: cell(0, 1) },
    { item: "e", rect: cell(1, 1) },
    { item: "f", rect: cell(2, 1) },
    { item: "g", rect: cell(0, 2.6) },
  ];
  const from = (name: string) => items.find((entry) => entry.item === name)?.rect ?? cell(9, 9);
  const others = (name: string) => items.filter((entry) => entry.item !== name);
  const move = (name: string, direction: "up" | "down" | "left" | "right") =>
    nearest(from(name), others(name), direction);

  test("the arrows go to the neighbor on the screen", () => {
    expect(move("b", "right")).toBe("c");
    expect(move("b", "left")).toBe("a");
    expect(move("b", "down")).toBe("e");
    expect(move("e", "up")).toBe("b");
  });

  test("down from a column the next row lacks lands on the nearest one there", () => {
    expect(move("f", "down")).toBe("g");
    expect(move("g", "up")).toBe("d");
  });

  test("past an edge nothing moves (the list scrolls instead)", () => {
    expect(move("a", "up")).toBeNull();
    expect(move("a", "left")).toBeNull();
    expect(move("c", "right")).toBeNull();
    expect(move("g", "down")).toBeNull();
  });
});

describe("the picker and the field", () => {
  test("the grid shows the groups, marks the chosen emoji, and puts it in the tab order", () => {
    const html = renderToString(<EmojiGrid query="" value="🚀" onPick={() => undefined} />);
    for (const group of EMOJI_GROUPS) expect(html).toContain(`>${group.name}</div>`);
    expect(html.match(/role="option"/g)?.length).toBe(ALL.length);
    expect(html).toMatch(/role="option" aria-selected="true" aria-label="🚀"[^>]*tabindex="0"/);
    expect(html.match(/tabindex="0"/g)?.length).toBe(1);
  });

  test("a search shows its matches in one list, or says nothing matches", () => {
    const html = renderToString(<EmojiGrid query="heart" value="" onPick={() => undefined} />);
    expect(html).toContain(">Results</div>");
    expect(html).not.toContain(">Smileys</div>");
    expect(html.match(/role="option"/g)?.length).toBe(7);
    // Without a chosen match, the first one is in the tab order.
    expect(html).toMatch(/aria-label="😍"[^>]*tabindex="0"/);
    expect(renderToString(<EmojiGrid query="zebra" value="" onPick={() => undefined} />)).toContain(
      "No emoji matches “zebra”. Paste one below."
    );
  });

  test("the field keeps the icon in a hidden input and offers Clear only while one is set", () => {
    const set = renderToString(<IconField value="📚" onChange={() => undefined} />);
    expect(set).toMatch(/<input type="hidden" name="icon" value="📚"/);
    expect(set).toContain(">Clear</button>");
    expect(set).toMatch(/aria-haspopup="dialog"/);
    expect(set).toContain('aria-label="Choose an icon"');
    expect(set).toContain('aria-label="Or paste any emoji"');
    const empty = renderToString(
      <IconField value="" onChange={() => undefined} error="Choose one emoji as the icon." />
    );
    expect(empty).toMatch(/<input type="hidden" name="icon" value=""/);
    expect(empty).not.toContain(">Clear</button>");
    expect(empty).toContain("none, choose one");
    expect(empty).toContain('aria-invalid="true"');
    expect(empty).toContain("Choose one emoji as the icon.");
  });
});
