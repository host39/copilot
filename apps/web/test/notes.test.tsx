// Settings, Notes: what a note shows, and the text a correction may have.

import type { NoteResponse } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import path, { link } from "@web/routes/path";
import { settingsSections } from "@web/routes/settings/layout";
import { NOTE_MAX_CHARS, NoteItem, noteDates, noteSchema } from "@web/routes/settings/notes/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const note: NoteResponse = {
  id: "note",
  chatId: "chat",
  chatTitle: "Garden",
  chatEnded: false,
  personaId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200",
  startsAt: "2026-12-01T10:00:00Z",
  endsAt: "2026-12-04T10:00:00Z",
  content: "The beds are **two** meters long.",
  createdAt: "2026-12-10T10:00:00Z",
  correctedAt: null,
};

const render = (shown: NoteResponse) =>
  renderToString(
    <MemoryRouter>
      <ul>
        <NoteItem note={shown} onEdit={() => undefined} onDelete={() => undefined} />
      </ul>
    </MemoryRouter>
  );

describe("notes", () => {
  test("a note names its chat and its days, and says when it was corrected", () => {
    const html = render(note);
    expect(html).toContain(`href="${link.chat("chat")}"`);
    expect(html).toContain(noteDates(note));
    expect(html).toContain("<strong>two</strong>");
    expect(html).not.toContain("Corrected");
    expect(render({ ...note, correctedAt: note.createdAt })).toContain("Corrected");
  });

  test("the note of a deleted thread leads nowhere", () => {
    const html = render({ ...note, chatEnded: true });
    expect(html).toContain("Garden");
    expect(html).toContain("Thread Deleted");
    expect(html).not.toContain("href=");
  });

  test("a note of one day has one date", () => {
    expect(noteDates(note)).toContain(" to ");
    expect(noteDates({ startsAt: note.startsAt, endsAt: note.startsAt })).not.toContain(" to ");
  });

  test("a correction has text, up to core's limit", () => {
    const valid = (content: string) => noteSchema.safeParse({ content }).success;
    expect([" ", "a".repeat(NOTE_MAX_CHARS + 1)].map(valid)).toEqual([false, false]);
    expect(valid("a".repeat(NOTE_MAX_CHARS))).toBe(true);
  });

  test("every server has the section", () => {
    const sections = settingsSections(false, { memory: false, plugins: false });
    expect(sections.map((section) => section.to)).toContain(path.notes);
  });
});
