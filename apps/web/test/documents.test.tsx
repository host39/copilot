// Documents the server reads: the state in the file lists, the sources of an answer, the switch
// that names the service, and the embedding model.

import type {
  AnswerSource,
  EmbeddingResponse,
  Features,
  FileResponse,
  SettingsResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { clearToken, setToken } from "@web/auth/token";
import { withSourceNames } from "@web/components/Chat/references";
import { DocumentState } from "@web/components/Files/DocumentState";
import { documentNote, isUnread } from "@web/components/Files/documents";
import { EmbeddingCard, workLeft } from "@web/components/Settings/EmbeddingModel";
import { Passage, SourcedText, SourceList } from "@web/components/Sources/Sources";
import { FeatureList } from "@web/routes/settings/features/page";
import type { ReactNode } from "react";
import { renderToString } from "react-dom/server";

const idle = () => undefined;
const FILE = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708401";

const file: FileResponse = {
  id: FILE,
  personaId: null,
  chatId: FILE,
  name: "manual.pdf",
  mediaType: "application/pdf",
  sizeBytes: 10,
  tokenEstimate: 10,
  pageCount: 12,
  document: null,
  included: false,
  createdAt: "2026-11-26T10:00:00Z",
};
const manual: AnswerSource = {
  reference: "1a2b3c4d:14",
  fileId: FILE,
  name: "manual.pdf",
  part: 14,
  page: 2,
  heading: null,
  scanned: false,
};
const care: AnswerSource = {
  reference: "00aa11bb:3",
  fileId: FILE,
  name: "care.docx",
  part: 3,
  page: null,
  heading: "Care",
  scanned: false,
};
const settings: SettingsResponse = {
  instructions: "",
  messageTokens: 50_000,
  memories: true,
  proposeMemories: false,
  search: true,
  documents: true,
  specialists: false,
  plugins: true,
  statistics: false,
};
const features: Features = {
  memory: true,
  retrieval: true,
  rag: true,
  specialists: true,
  plugins: true,
};

function render(element: ReactNode, data: [readonly unknown[], unknown][] = []): string {
  const client = new QueryClient();
  setToken("token");
  for (const [key, value] of data) client.setQueryData(key, value);
  return renderToString(<QueryClientProvider client={client}>{element}</QueryClientProvider>);
}

afterEach(clearToken);

describe("the state of a document", () => {
  const note = (document: FileResponse["document"], reads = true, pageCount: number | null = 12) =>
    documentNote({ mediaType: "application/pdf", document, pageCount }, reads);

  test("says how far it is, and offers Try Again only after a failure", () => {
    expect(note(null)?.text).toBe("Waiting to Be Read");
    expect(note(null, false)).toBeNull();
    expect(note({ state: "reading" })?.text).toBe("Reading...");
    expect(note({ state: "ready", blankPages: 0, scans: null })?.text).toBe("Ready to Search");
    expect(note({ state: "ready", blankPages: 3, scans: null })?.text).toContain(
      "3 of 12 pages have no text"
    );
    expect(note({ state: "ready", blankPages: 12, scans: null })?.text).toContain(
      "No text was found"
    );
    expect(note({ state: "ready", blankPages: 1, scans: null }, true, null)?.text).toContain(
      "No text"
    );
    expect(note({ state: "failed", reason: "damaged" })?.action).toBe("retry");
    expect(note({ state: "failed", reason: "damaged" }, false)?.action).toBeNull();
    expect(documentNote({ ...file, mediaType: "text/plain" }, true)).toBeNull();
  });

  test("only a document that is not read yet is asked about again", () => {
    expect(isUnread(file)).toBe(true);
    expect(isUnread({ ...file, document: { state: "reading" } })).toBe(true);
    expect(isUnread({ ...file, document: { state: "ready", blankPages: 0, scans: null } })).toBe(
      false
    );
    expect(isUnread({ ...file, mediaType: "image/png" })).toBe(false);
  });

  test("scanned pages are being read, or wait for the user with an estimate", () => {
    const ready = (pages: number, waiting: boolean, cost: number | null) =>
      ({ state: "ready", blankPages: 40, scans: { pages, waiting, cost } }) as const;
    expect(note(ready(1, false, null))?.text).toBe("Reading 1 scanned page...");
    expect(note(ready(40, true, 0.08))).toMatchObject({
      text: "40 scanned pages not read yet, about $0.08",
      action: "scan",
    });
    expect(note(ready(40, true, null), false)?.action).toBeNull();
    expect(isUnread({ ...file, document: ready(3, false, null) })).toBe(true);
    expect(isUnread({ ...file, document: ready(40, true, null) })).toBe(false);
    const html = render(
      <DocumentState file={{ ...file, document: ready(40, true, 0.08) }} onChanged={idle} />,
      [
        [keys.settings, settings],
        [keys.capabilities, { features, embeddingService: null, scanService: "Ollama" }],
      ]
    );
    expect(html).toContain("Read the Scanned Pages of manual.pdf");
    expect(html).toContain("Read Scans");
  });

  test("a failed document has a Try Again button that names it", () => {
    const html = render(
      <DocumentState
        file={{ ...file, document: { state: "failed", reason: "encrypted" } }}
        onChanged={idle}
      />,
      [
        [keys.settings, settings],
        [keys.capabilities, { features, embeddingService: null, scanService: null }],
      ]
    );
    expect(html).toContain("opens only with a password");
    expect(html).toContain("Try to Read manual.pdf Again");
  });
});

describe("the sources of an answer", () => {
  const text = "Closes at **80** [[1a2b3c4d:14, 00000000:1]]. Oil it [[00aa11bb:3,1a2b3c4d:14]].";

  test("the text has a button for each source and no unknown one", () => {
    const html = render(<SourcedText text={text} sources={[manual, care]} />);
    expect(html).toContain('aria-label="Source 1: manual.pdf, page 2"');
    expect(html).toContain('aria-label="Source 2: care.docx, Care"');
    expect(html.match(/<button/g)).toHaveLength(3);
    expect(html).not.toContain("[[");
    expect(html).not.toMatch(/[\uE000\uE001]/);
  });

  test("a source from a scan says so, and its passage warns", () => {
    const scan = { ...manual, scanned: true };
    expect(render(<SourceList sources={[scan]} />)).toContain("page 2, scan");
    expect(render(<Passage source={scan} />)).toContain("A model read this from a picture");
    expect(render(<Passage source={manual} />)).not.toContain("A model read this");
  });

  test("a model cannot make a number itself, and code stays as it is", () => {
    const forged = '\uE0000\uE001 <cite title="0">x</cite>\n\n    let a = 1 [[1a2b3c4d:14]];';
    const html = render(<SourcedText text={forged} sources={[manual]} />);
    expect(html).not.toContain("source-number");
    expect(html).toContain("let a = 1;");
  });

  test("the list numbers them, and a passage shows its page and text", () => {
    const list = render(<SourceList sources={[manual, care]} />);
    expect(list).toContain('aria-label="Source 2: care.docx, Care"');
    const html = render(<Passage source={manual} />, [
      [keys.passage(FILE, 14), { ...manual, text: "The valve <b>closes</b>." }],
    ]);
    expect(html).toContain("Page 2");
    expect(html).toContain("The valve &lt;b&gt;closes&lt;/b&gt;.");
  });

  test("a copy names file and page", () => {
    expect(withSourceNames(text, [manual, care])).toBe(
      "Closes at **80** (manual.pdf, page 2). Oil it (manual.pdf, page 2; care.docx, Care)."
    );
    expect(withSourceNames(text, [])).toBe("Closes at **80**. Oil it.");
  });
});

test("the switch names the service that gets the text", () => {
  const list = (text: string | null, pictures: string | null = null) =>
    render(
      <FeatureList
        settings={settings}
        features={features}
        services={{ text, pictures }}
        busy={false}
        onChange={idle}
      />
    );
  expect(list("Example AI")).toContain("sent to Example AI");
  expect(list(null, "Example Eyes")).toContain(
    "Pictures of scanned pages are sent to Example Eyes"
  );
  expect(list(null)).not.toContain("sent to");
});

describe("the embedding model", () => {
  const waiting: EmbeddingResponse = {
    service: "Example AI",
    model: "example/embedding",
    confirmed: false,
    files: 3,
    notes: 0,
    tokens: 12_000,
    cost: 0.0012,
    error: null,
  };
  const card = (embedding: EmbeddingResponse) =>
    render(<EmbeddingCard embedding={embedding} busy={false} onConfirm={idle} />);

  test("the work left has an estimate, without a price for a local model", () => {
    expect(workLeft(waiting)).toBe("3 files left, about 12K tokens and $0.0012");
    expect(workLeft({ ...waiting, files: 1, cost: 0 })).toBe("1 file left, about 12K tokens");
    expect(workLeft({ ...waiting, files: 0 })).toBe("Every document and note is ready.");
    expect(workLeft({ ...waiting, notes: 1, cost: 0 })).toBe(
      "3 files and 1 note left, about 12K tokens"
    );
  });

  test("only one that waits has a start button", () => {
    expect(card(waiting)).toContain("Start Using This Model");
    expect(card(waiting)).toContain("go to Example AI");
    const working = card({ ...waiting, confirmed: true, error: "The key was rejected." });
    expect(working).not.toContain("Start Using This Model");
    expect(working).toContain("The key was rejected.");
  });
});
