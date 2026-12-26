// Personas and their files: the request helpers (uploads with progress included), the capacity
// bar's rules, the persona forms, the model picker's rules, and the screens.

import type {
  Capacity,
  FileResponse,
  ModelResponse,
  PersonaDetailsResponse,
  PersonaResponse,
  UserResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ApiError, resetTransport, responseHeaders, setTransport } from "@web/api/client";
import {
  deleteFile,
  fetchFileContent,
  fetchPersonaFiles,
  moveFile,
  type UploadProgress,
  updateFile,
  uploadFile,
} from "@web/api/routes/files";
import { keys } from "@web/api/routes/keys";
import {
  createPersona,
  deletePersona,
  fetchPersona,
  fetchPersonas,
  updatePersona,
} from "@web/api/routes/personas";
import { clearToken, getToken, setToken } from "@web/auth/token";
import {
  fitLevel,
  groupModels,
  levelLabel,
  modelSummary,
  reasoningLevels,
  recentModels,
  startModel,
} from "@web/components/ModelPicker/models";
import { FilePanel } from "@web/components/Persona/FilePanel";
import PersonaRole from "@web/components/Persona/PersonaRole";
import {
  everyone,
  firstAssistant,
  newRole,
  roleLabel,
  roleSchema,
} from "@web/components/Persona/roles";
import { fieldErrors } from "@web/forms";
import path from "@web/routes/path";
import AddPersona from "@web/routes/persona/add";
import { nextTab } from "@web/routes/persona/details";
import {
  addUpload,
  capacityAfter,
  capacityLevel,
  capacityNote,
  capacityText,
  fileDetails,
  largest,
  size,
  tally,
  type Upload,
  uploadPercent,
  uploads,
  uploadWarning,
} from "@web/routes/persona/files";
import {
  identitySchema,
  instructionsBody,
  isIcon,
  modelBody,
  newPersonaSchema,
  personaLabel,
  toolsBody,
} from "@web/routes/persona/forms";
import PersonaPage from "@web/routes/persona/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { z } from "zod";

const AT = "2026-11-26T10:00:00Z";
const PERSONA = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";
const OTHER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708201";
const FILE = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708210";
const MODEL = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708101";
const SERVER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708300";

type Call = { url: string; method: string; headers: Headers; body: BodyInit | null | undefined };
let calls: Call[] = [];

function serve(answer: () => Response): void {
  setTransport({
    server: () => "",
    token: () => "token",
    fetch: async (input, init) => {
      calls.push({
        url: input,
        method: init?.method ?? "GET",
        headers: new Headers(init?.headers),
        body: init?.body,
      });
      return answer();
    },
  });
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

/** The one request the last call sent. */
function sent(): { url: string; method: string; body: unknown } {
  expect(calls).toHaveLength(1);
  const call = calls[0] as Call;
  return {
    url: call.url,
    method: call.method,
    body: typeof call.body === "string" ? JSON.parse(call.body) : call.body,
  };
}

const persona: PersonaResponse = {
  id: PERSONA,
  name: "Research",
  icon: "📚",
  instructions: "Answer briefly.",
  defaultModelId: null,
  reasoning: null,
  builtinTools: [],
  toolServerIds: [],
  pinned: false,
  kind: "assistant",
  privileged: false,
  parentId: null,
  purpose: "",
  createdAt: AT,
  updatedAt: AT,
};

function file(name: string, tokens: number, extra: Partial<FileResponse> = {}): FileResponse {
  return {
    id: FILE,
    personaId: PERSONA,
    chatId: null,
    name,
    mediaType: "text/plain",
    sizeBytes: tokens * 4,
    tokenEstimate: tokens,
    pageCount: null,
    document: null,
    included: true,
    createdAt: AT,
    ...extra,
  };
}

const capabilities = {
  vision: false,
  pdf: false,
  tools: true,
  audioIn: false,
  audioOut: false,
  imageOut: false,
  imageOnly: false,
  reasoning: false,
  reasoningLevels: [],
  defaultReasoning: null,
};

function model(id: string, displayName: string, extra: Partial<ModelResponse> = {}): ModelResponse {
  return {
    id,
    providerId: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100",
    providerName: "Mock",
    kind: "openai",
    preset: "custom",
    remoteId: displayName.toLowerCase(),
    displayName,
    contextWindow: null,
    maxOutputTokens: null,
    capabilities,
    reasoningOffWithTools: false,
    isDefault: false,
    ...extra,
  };
}

/** The field errors of a failed parse, or the parsed value. */
function parse<S extends z.ZodType>(schema: S, input: unknown) {
  const parsed = schema.safeParse(input);
  return parsed.success ? { value: parsed.data } : { errors: fieldErrors(parsed.error) };
}

afterEach(() => {
  calls = [];
  clearToken();
  resetTransport();
});

describe("the persona request helpers", () => {
  test("lists assistants and agents", async () => {
    serve(() => json({ items: [persona], total: 1 }));
    expect(await fetchPersonas()).toEqual([persona]);
    expect(sent()).toEqual({ url: "/api/personas", method: "GET", body: undefined });
  });

  test("reads a persona with its capacity", async () => {
    const details = { ...persona, capacity: { used: 10, window: null, level: "unknown" } };
    serve(() => json({ data: details }));
    expect(await fetchPersona(PERSONA)).toEqual(details);
    expect(sent().url).toBe(`/api/personas/${PERSONA}`);
  });

  test("creates, changes, and deletes", async () => {
    serve(() => json({ data: persona }, 201));
    await createPersona({ name: "Research", icon: "📚" });
    expect(sent()).toEqual({
      url: "/api/personas",
      method: "POST",
      body: { name: "Research", icon: "📚" },
    });

    calls = [];
    serve(() => json({ data: persona }));
    await updatePersona(PERSONA, { defaultModelId: null, pinned: true });
    expect(sent()).toEqual({
      url: `/api/personas/${PERSONA}`,
      method: "PATCH",
      body: { defaultModelId: null, pinned: true },
    });

    calls = [];
    serve(() => new Response(null, { status: 204 }));
    await deletePersona(PERSONA);
    expect(sent()).toEqual({ url: `/api/personas/${PERSONA}`, method: "DELETE", body: undefined });
  });
});

describe("the file request helpers", () => {
  test("lists, includes, moves, and deletes files", async () => {
    serve(() => json({ items: [file("a.txt", 10)], total: 1 }));
    expect((await fetchPersonaFiles(PERSONA))[0]?.name).toBe("a.txt");
    expect(sent().url).toBe(`/api/personas/${PERSONA}/files`);

    calls = [];
    serve(() => json({ data: file("a.txt", 10, { included: false }) }));
    await updateFile(FILE, { included: false });
    expect(sent()).toEqual({
      url: `/api/files/${FILE}`,
      method: "PATCH",
      body: { included: false },
    });

    calls = [];
    serve(() => json({ data: file("a.txt", 10, { personaId: OTHER }) }));
    expect((await moveFile(FILE, OTHER)).personaId).toBe(OTHER);
    expect(sent()).toEqual({
      url: `/api/files/${FILE}/move`,
      method: "POST",
      body: { personaId: OTHER },
    });

    calls = [];
    serve(() => new Response(null, { status: 204 }));
    await deleteFile(FILE);
    expect(sent()).toEqual({ url: `/api/files/${FILE}`, method: "DELETE", body: undefined });
  });

  test("downloads bytes with the token, never through a URL that carries it", async () => {
    serve(() => new Response("hello", { headers: { "Content-Type": "text/plain" } }));
    const blob = await fetchFileContent(FILE);
    expect(await blob.text()).toBe("hello");
    expect(calls[0]?.url).toBe(`/api/files/${FILE}/content`);
    expect(calls[0]?.headers.get("Authorization")).toBe("Bearer token");
  });

  test("without XMLHttpRequest an upload goes through the client as one `file` part", async () => {
    setTransport({ upload: null });
    serve(() => json({ data: file("notes.md", 3) }, 201));
    const seen: UploadProgress[] = [];
    const saved = await uploadFile({ personaId: PERSONA }, new Blob(["# Notes"]), "notes.md", {
      onProgress: (progress) => seen.push(progress),
    });
    expect(saved.name).toBe("notes.md");
    const call = calls[0] as Call;
    expect(call.url).toBe(`/api/personas/${PERSONA}/files`);
    expect(call.method).toBe("POST");
    const body = call.body as FormData;
    expect([...body.keys()]).toEqual(["file"]);
    expect((body.get("file") as File).name).toBe("notes.md");
    expect(seen).toEqual([{ loaded: 7, total: 7 }]);
  });

  test("chat attachments go to the chat's route", async () => {
    setTransport({ upload: null });
    serve(() => json({ data: file("a.png", 1600, { personaId: null, chatId: OTHER }) }, 201));
    await uploadFile({ chatId: OTHER }, new Blob(["x"]), "a.png");
    expect(calls[0]?.url).toBe(`/api/chats/${OTHER}/files`);
  });
});

type ProgressHandler = (event: {
  lengthComputable: boolean;
  loaded: number;
  total: number;
}) => void;

/** Stands in for `XMLHttpRequest`: records the request and answers when told to. */
class FakeRequest {
  static last: FakeRequest | undefined;
  method = "";
  url = "";
  /** Header names in lower case, as `Headers` hands them over. */
  headers: Record<string, string> = {};
  body: unknown;
  status = 0;
  statusText = "";
  responseText = "";
  answerHeaders = "";
  upload: { onprogress: ProgressHandler | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;

  open(method: string, url: string) {
    this.method = method;
    this.url = url;
  }
  setRequestHeader(name: string, value: string) {
    this.headers[name.toLowerCase()] = value;
  }
  getAllResponseHeaders() {
    return this.answerHeaders;
  }
  send(body: unknown) {
    this.body = body;
    FakeRequest.last = this;
  }
  abort() {
    this.onabort?.();
  }
  respond(status: number, body: unknown, headers: Record<string, string> = {}) {
    this.status = status;
    this.responseText = typeof body === "string" ? body : JSON.stringify(body);
    this.answerHeaders = Object.entries(headers)
      .map(([name, value]) => `${name}: ${value}\r\n`)
      .join("");
    this.onload?.();
  }
}

/** A progress listener, so uploads take the `XMLHttpRequest` path. */
const onProgress = () => undefined;

function fakeRequests(): void {
  FakeRequest.last = undefined;
  setTransport({ upload: () => new FakeRequest() as unknown as XMLHttpRequest });
}

function current(): FakeRequest {
  const request = FakeRequest.last;
  if (!request) throw new Error("no upload was sent");
  return request;
}

describe("uploads with progress", () => {
  test("send the token, a request id, and report each progress event", async () => {
    fakeRequests();
    setToken("token");
    const seen: UploadProgress[] = [];
    const pending = uploadFile({ personaId: PERSONA }, new Blob(["0123456789"]), "a.txt", {
      onProgress: (progress) => seen.push(progress),
    });
    const request = current();
    expect(request.method).toBe("POST");
    expect(request.url).toBe(`/api/personas/${PERSONA}/files`);
    expect(request.headers.authorization).toBe("Bearer token");
    expect(request.headers["x-request-id"]).toMatch(/^[0-9a-f-]{36}$/);
    expect(request.headers.accept).toBe("application/json");
    expect(request.headers["content-type"]).toBeUndefined();
    expect((request.body as FormData).get("file")).toBeInstanceOf(Blob);

    request.upload.onprogress?.({ lengthComputable: true, loaded: 4, total: 10 });
    request.upload.onprogress?.({ lengthComputable: false, loaded: 0, total: 0 });
    request.respond(201, { data: file("a.txt", 3) });
    expect((await pending).name).toBe("a.txt");
    expect(seen).toEqual([
      { loaded: 4, total: 10 },
      { loaded: 10, total: 10 },
    ]);
  });

  test("a request without progress never takes the upload path", async () => {
    fakeRequests();
    serve(() => json({ data: file("a.txt", 3) }));
    await updateFile(FILE, { name: "a.txt" });
    expect(FakeRequest.last).toBeUndefined();
    expect(calls).toHaveLength(1);
  });

  test("a rejected upload throws the server's message and field", async () => {
    fakeRequests();
    const pending = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.exe", { onProgress });
    current().respond(
      400,
      { error: "This file type is not supported.", code: "VALIDATION_ERROR", field: "file" },
      { "X-Request-Id": "req-1" }
    );
    const error = await pending.catch((failure: unknown) => failure);
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({
      status: 400,
      message: "This file type is not supported.",
      field: "file",
      requestId: "req-1",
    });
  });

  test("a rejected token signs out, as other requests do", async () => {
    fakeRequests();
    setToken("token");
    const pending = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", { onProgress });
    current().respond(401, { error: "Sign in again.", code: "UNAUTHORIZED" });
    await pending.catch(() => undefined);
    expect(getToken()).toBeNull();
  });

  test("network failures and aborts read like the client's", async () => {
    fakeRequests();
    const failing = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", { onProgress });
    current().onerror?.();
    expect(await failing.catch((failure: unknown) => failure)).toMatchObject({
      status: 0,
      code: "NETWORK_ERROR",
    });

    const controller = new AbortController();
    const aborted = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", {
      signal: controller.signal,
      onProgress,
    });
    controller.abort();
    expect(await aborted.catch((failure: unknown) => (failure as Error).name)).toBe("AbortError");

    const before = new AbortController();
    before.abort();
    const early = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", {
      signal: before.signal,
      onProgress,
    });
    expect(await early.catch((failure: unknown) => (failure as Error).name)).toBe("AbortError");
  });

  test("answers the schema does not know, and plain-text failures, read like the client's", async () => {
    fakeRequests();
    const odd = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", { onProgress });
    current().respond(201, {}, { "X-Request-Id": "id-1" });
    expect(await odd.catch((failure: unknown) => failure)).toMatchObject({
      code: "INVALID_RESPONSE",
      requestId: "id-1",
    });

    const plain = uploadFile({ personaId: PERSONA }, new Blob(["x"]), "a.txt", { onProgress });
    current().respond(502, "Bad gateway", { "Retry-After": "5" });
    expect(await plain.catch((failure: unknown) => failure)).toMatchObject({
      message: "The server answered with status 502.",
      retryAfterSecs: 5,
    });
  });

  test("response headers parse line by line, skipping what `Headers` refuses", () => {
    const headers = responseHeaders(
      "Content-Type: application/json\r\nX-Request-Id: a:b\r\nbad line\r\n"
    );
    expect(headers.get("content-type")).toBe("application/json");
    expect(headers.get("x-request-id")).toBe("a:b");
  });
});

describe("the capacity bar", () => {
  const at = (used: number, window: number | null = 1_000): Capacity => ({
    used,
    window,
    level: capacityLevel(used, window),
  });

  test("warns past 80% and blocks past 100%, like core", () => {
    expect(capacityLevel(800, 1_000)).toBe("fits");
    expect(capacityLevel(801, 1_000)).toBe("warn");
    expect(capacityLevel(1_000, 1_000)).toBe("warn");
    expect(capacityLevel(1_001, 1_000)).toBe("over");
    expect(capacityLevel(5, null)).toBe("unknown");
    expect(capacityLevel(5, 0)).toBe("unknown");
  });

  test("adds and removes included tokens", () => {
    expect(capacityAfter(at(700), 200)).toEqual({ used: 900, window: 1_000, level: "warn" });
    expect(capacityAfter(at(900), -950)).toEqual({ used: 0, window: 1_000, level: "fits" });
  });

  test("labels the bar with tokens and the share", () => {
    expect(capacityText(at(12_000, 128_000))).toBe("12K of 128K tokens (9%)");
    expect(capacityText(at(12_000, null))).toBe("About 12K tokens");
  });

  test("names the largest included files when sending is blocked", () => {
    const files = [
      file("small.md", 100),
      file("big.pdf", 90_000),
      file("skipped.pdf", 500_000, { included: false }),
      file("mid.txt", 20_000),
      file("tiny.txt", 10),
    ];
    expect(largest(files).map((item) => item.name)).toEqual(["big.pdf", "mid.txt", "small.md"]);
    expect(capacityNote(at(110_110, 100_000), files, true)).toBe(
      "Sending is blocked: the included files do not fit the default model's context window. Turn off or remove some, starting with the largest: big.pdf (90K), mid.txt (20K), small.md (100)."
    );
  });

  test("explains a missing window and the warning", () => {
    expect(capacityNote(at(5, null), [], false)).toContain("Choose a default model");
    expect(capacityNote(at(5, null), [], true)).toContain("context window is unknown");
    expect(capacityNote(at(900), [], true)).toContain("more than 80%");
    expect(capacityNote(at(100), [], true)).toBeNull();
  });

  test("uploads that run at once warn against the total before each", () => {
    const server = at(500);
    let counted = tally(null, server);
    const first = addUpload(counted, 200);
    expect(first.warning).toBeNull();
    counted = tally(first.next, server);
    expect(counted.used).toBe(700);
    const second = addUpload(counted, 200);
    expect(second.warning).toBe(
      "The included files now fill 90% of the default model's context window."
    );
    // A new answer from the server starts the count over from its total.
    expect(tally(second.next, at(900)).used).toBe(900);
  });

  test("an upload warns when it crosses 80% or 100%, once", () => {
    expect(uploadWarning(at(700), 150)).toBe(
      "The included files now fill 85% of the default model's context window."
    );
    expect(uploadWarning(at(900), 200)).toContain("sending is blocked");
    expect(uploadWarning(at(850), 10)).toBeNull();
    expect(uploadWarning(at(10), 10)).toBeNull();
    expect(uploadWarning(at(10, null), 10_000)).toBeNull();
  });
});

describe("file details and uploads", () => {
  test("sizes read in bytes, KB, and MB", () => {
    expect(size(1)).toBe("1 byte");
    expect(size(512)).toBe("512 bytes");
    expect(size(1_536)).toBe("1.5 KB");
    expect(size(25 * 1024 * 1024)).toBe("25 MB");
  });

  test("describes a file by kind, pages, size, and tokens", () => {
    expect(
      fileDetails(
        file("paper.pdf", 36_000, {
          mediaType: "application/pdf",
          pageCount: 12,
          document: null,
          sizeBytes: 1_258_291,
        })
      )
    ).toBe("PDF · 12 pages · 1.2 MB · about 36K tokens");
    expect(fileDetails(file("a.png", 1_600, { mediaType: "image/png", sizeBytes: 2_048 }))).toBe(
      "Image · 2 KB · about 2K tokens"
    );
  });

  test("tracks each upload from start to done or failure", () => {
    let list: Upload[] = [];
    list = uploads(list, { type: "start", key: "a", name: "a.txt", total: 10 });
    list = uploads(list, { type: "start", key: "b", name: "b.txt", total: 0 });
    list = uploads(list, { type: "progress", key: "a", loaded: 20, total: 10 });
    expect(list[0]).toMatchObject({ loaded: 10, status: "uploading" });
    expect(uploadPercent(list[0] as Upload)).toBe(100);
    expect(uploadPercent(list[1] as Upload)).toBe(0);

    // A clean upload leaves the list; one with a warning stays until dismissed.
    expect(uploads(list, { type: "done", key: "a" }).map((item) => item.key)).toEqual(["b"]);
    list = uploads(list, { type: "done", key: "a", warning: "Past 80%" });
    expect(list[0]).toMatchObject({ status: "done", message: "Past 80%" });
    list = uploads(list, { type: "failed", key: "b", message: "Too large." });
    expect(list[1]).toMatchObject({ status: "failed", message: "Too large." });
    expect(uploadPercent(list[1] as Upload)).toBe(100);
    // Progress after the end changes nothing.
    expect(uploads(list, { type: "progress", key: "b", loaded: 1, total: 2 })).toEqual(list);
    expect(uploads(list, { type: "dismiss", key: "a" })).toHaveLength(1);
  });
});

describe("the persona forms", () => {
  const input = {
    name: "Research",
    icon: "",
    instructions: "",
    defaultModelId: "",
    ...newRole("assistant"),
  };

  test("it needs a one-line name of at most 100 characters", () => {
    expect(parse(newPersonaSchema, { ...input, name: " " })).toEqual({
      errors: { name: "Name is required." },
    });
    expect(parse(newPersonaSchema, { ...input, name: "a\nb" })).toEqual({
      errors: { name: "Name must be a single line." },
    });
    expect(parse(newPersonaSchema, { ...input, name: "x".repeat(101) })).toEqual({
      errors: { name: "Name must be at most 100 characters." },
    });
    expect(
      parse(newPersonaSchema, {
        ...input,
        name: " Research ",
        icon: " 📚 ",
        instructions: " Be brief. ",
        purpose: " Reads papers. ",
      })
    ).toEqual({
      value: {
        name: "Research",
        icon: "📚",
        instructions: "Be brief.",
        kind: "assistant",
        privileged: false,
        purpose: "Reads papers.",
      },
    });
  });

  test("only an assistant has privileges, and only an agent belongs to one", () => {
    const role = { privileged: true, parentId: OTHER, purpose: "" };
    expect(roleSchema.parse({ ...role, kind: "assistant" })).toEqual({
      kind: "assistant",
      privileged: true,
      parentId: null,
      purpose: "",
    });
    expect(roleSchema.parse({ ...role, kind: "agent" })).toEqual({
      kind: "agent",
      privileged: false,
      parentId: OTHER,
      purpose: "",
    });
    expect(parse(roleSchema, { ...role, kind: "agent", purpose: "x".repeat(301) })).toEqual({
      errors: { purpose: "Purpose must be at most 300 characters." },
    });
  });

  test("the icon is empty or one emoji, by core's rule", () => {
    for (const icon of ["📁", "👨‍👩‍👧‍👦", "🇩🇪", "1️⃣", " 🚀 ", ""]) {
      expect(isIcon(icon)).toBe(true);
    }
    for (const icon of ["ab", "x", "🚀 🚀", "🚀".repeat(11), "a\u0007é"]) {
      expect(isIcon(icon)).toBe(false);
    }
    expect(parse(newPersonaSchema, { ...input, icon: "ab" })).toEqual({
      errors: { icon: "Choose one emoji as the icon." },
    });
  });

  test("the panels send only what changed", () => {
    expect(parse(identitySchema(persona), { name: "Research", icon: "📚" })).toEqual({ value: {} });
    expect(parse(identitySchema(persona), { name: "Papers", icon: "" })).toEqual({
      value: { name: "Papers", icon: "" },
    });
    expect(instructionsBody(persona, " Answer briefly. ")).toEqual({});
    expect(instructionsBody(persona, "")).toEqual({ instructions: "" });
    expect(modelBody(persona, null, null)).toEqual({});
    expect(modelBody({ ...persona, defaultModelId: MODEL, reasoning: "high" }, null, null)).toEqual(
      { defaultModelId: null, reasoning: null }
    );
    expect(toolsBody({ ...persona, toolServerIds: [SERVER, OTHER] }, [OTHER, SERVER], [])).toEqual(
      {}
    );
    expect(toolsBody(persona, [SERVER], ["schedules"])).toEqual({
      toolServerIds: [SERVER],
      builtinTools: ["schedules"],
    });
  });

  test("labels it with its icon", () => {
    expect(personaLabel(persona)).toBe("📚 Research");
    expect(personaLabel({ ...persona, icon: "" })).toBe("Research");
  });
});

describe("the model picker's rules", () => {
  const thinking = model("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708102", "Thinker", {
    providerId: OTHER,
    providerName: "Other",
    contextWindow: 200_000,
    capabilities: {
      ...capabilities,
      vision: true,
      reasoning: true,
      reasoningLevels: ["low", "high"],
      defaultReasoning: "high",
    },
  });

  test("groups models by connection", () => {
    const groups = groupModels([
      model(MODEL, "GPT"),
      thinking,
      model("0196f6a4-7c1e-7d2a-9b3c-4d5e6f708104", "Second"),
    ]);
    expect(groups.map((group) => [group.provider, group.models.map((m) => m.displayName)])).toEqual(
      [
        ["Mock", ["GPT", "Second"]],
        ["Other", ["Thinker"]],
      ]
    );
  });

  test("recent models keep the order of the picks, skip models that are gone, and need a long list", () => {
    const ids = ["1", "2", "3", "4", "5"].map((n) => `0196f6a4-7c1e-7d2a-9b3c-4d5e6f70810${n}`);
    const all = ids.map((id, at) => model(id, `M${at}`));
    const gone = all.filter((item) => item.id !== ids[1]);
    const names = (list: ReturnType<typeof recentModels>) => list.map((item) => item.displayName);
    expect(names(recentModels(gone, [ids[2], ids[1], ids[0], ids[3]]))).toEqual(["M2", "M0", "M3"]);
    expect(names(recentModels(gone, ["unknown"]))).toEqual([]);
    expect(recentModels(all.slice(0, 3), [ids[0]])).toEqual([]);
  });

  test("offers the reported reasoning levels, all four when none are reported", () => {
    expect(reasoningLevels(model(MODEL, "GPT"))).toEqual([]);
    expect(reasoningLevels(thinking)).toEqual(["low", "high"]);
    const unreported = { ...thinking.capabilities, reasoningLevels: [] };
    expect(reasoningLevels({ ...thinking, capabilities: unreported })).toEqual([
      "off",
      "low",
      "medium",
      "high",
    ]);
    expect(levelLabel(null, thinking)).toBe("Default (high)");
    expect(levelLabel(null)).toBe("Default");
    expect(levelLabel("low")).toBe("Low");
    expect(fitLevel(thinking, "medium")).toBeNull();
    expect(fitLevel(thinking, "low")).toBe("low");
    expect(fitLevel(model(MODEL, "GPT"), "low")).toBeNull();
  });

  test("summarizes flags and the context window", () => {
    expect(modelSummary(thinking)).toBe("Images, Tools, Reasoning · 200K context");
    expect(
      modelSummary(model(MODEL, "Plain", { capabilities: { ...capabilities, tools: false } }))
    ).toBe("Text only");
  });

  test("a new chat starts with the assistant's model, then the latest chat's, then the first", () => {
    const list = [model(MODEL, "GPT"), thinking];
    expect(startModel(list, thinking.id, MODEL)?.id).toBe(thinking.id);
    expect(startModel(list, null, "gone", MODEL)?.id).toBe(MODEL);
    expect(startModel(list, undefined, null)?.id).toBe(MODEL);
    expect(startModel([])).toBeUndefined();
  });
});

const user: UserResponse = {
  id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
  username: "ada",
  displayName: "Ada",
  role: "user",
  disabled: false,
  pending: false,
  createdAt: AT,
  updatedAt: AT,
};

describe("the persona screens", () => {
  function card(item: PersonaResponse, all: PersonaResponse[]) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(keys.personaList, all);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <PersonaRole persona={item} />
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  function render(entry: string, data: [readonly unknown[], unknown][]) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    for (const [key, value] of data) client.setQueryData(key, value);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[entry]}>
          <Routes>
            <Route path={path.assistantNew} element={<AddPersona kind="assistant" />} />
            <Route path={path.agentNew} element={<AddPersona kind="agent" />} />
            <Route path={path.persona} element={<PersonaPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  const details: PersonaDetailsResponse = {
    ...persona,
    defaultModelId: MODEL,
    toolServerIds: [SERVER],
    capacity: { used: 120_000, window: 100_000, level: "over" },
  };

  const team = [
    { ...persona, name: "Fitness" },
    { ...persona, id: OTHER, name: "Food", kind: "agent" as const, parentId: PERSONA },
    { ...persona, id: MODEL, name: "Copilot", privileged: true },
    { ...persona, id: SERVER, name: "Writer", kind: "agent" as const },
  ];

  test("each has a role in words, and an assistant's own agents come after it", () => {
    expect(everyone(team).map((item) => [item.name, roleLabel(item, team)])).toEqual([
      ["Copilot", "Privileged Assistant"],
      ["Fitness", "Assistant"],
      ["Food", "Agent of Fitness"],
      ["Writer", "Agent"],
    ]);
    expect(firstAssistant(team)?.name).toBe("Copilot");
    expect(firstAssistant([])).toBeNull();
  });

  test("the role card names the purpose and an assistant's own agents", () => {
    const html = card({ ...persona, purpose: "Plans training." }, team);
    expect(html).toContain("Plans training.");
    expect(html).toContain(`href="/assistants/${OTHER}"`);
    expect(card({ ...persona, id: SERVER }, team)).toContain("No purpose yet.");
  });

  test("a new assistant chooses its privileges, a new agent who may ask it", () => {
    const features = [
      ["capabilities"],
      { features: { memory: true, retrieval: true, rag: true, specialists: true, plugins: true } },
    ] as [readonly unknown[], unknown];
    const assistant = render(path.assistantNew, [[keys.personaList, team]]);
    expect(assistant).toContain("New Assistant");
    expect(assistant).toContain('name="name"');
    expect(assistant).toContain('name="icon"');
    expect(assistant).toContain('name="instructions"');
    // A server without agents has only assistants with privileges, so it does not ask.
    expect(assistant).not.toContain("Privileged");
    expect(render(path.assistantNew, [features])).toContain("Privileged");
    const agent = render(path.agentNew, [features, [keys.personaList, team]]);
    expect(agent).toContain("Who May Ask It");
    expect(agent).toContain("Only Fitness");
    expect(agent).not.toContain("Only Copilot");
    expect(agent).not.toContain("Privileged");
  });

  test("its page shows its chats and a card for its instructions, files, model, and tools", () => {
    const html = render(`/assistants/${PERSONA}`, [
      [keys.persona(PERSONA), details],
      [
        keys.personaFiles(PERSONA),
        [
          file("big.pdf", 100_000, { mediaType: "application/pdf", pageCount: 33 }),
          file("notes.md", 20_000, { included: false, mediaType: "text/markdown" }),
        ],
      ],
      [keys.models, [model(MODEL, "GPT", { contextWindow: 100_000 })]],
      [
        keys.toolServers,
        [
          {
            id: SERVER,
            name: "Search",
            url: "https://mcp.example.com",
            enabled: true,
            approval: "ask",
            slug: "search",
            credentials: "missing",
            authMode: "none",
            oauth: null,
            protocolVersion: null,
            toolModes: {},
            tools: [],
            toolsFetchedAt: null,
            reviewRequired: false,
            reviewToken: "shown-list",
            shared: null,
            access: "owner",
            createdAt: AT,
            updatedAt: AT,
          },
        ],
      ],
      [
        keys.chatList({ personaId: PERSONA, main: false, closed: false }),
        { pages: [{ items: [], next: null }], pageParams: [null] },
      ],
    ]);
    expect(html).toContain("📚");
    expect(html).toMatch(/<h1[^>]*>Research</);
    expect(html).toContain("New Thread</a>");
    expect(html).toContain("No Threads Yet");
    expect(html).toContain("Answer briefly.");
    expect(html).toContain("120K of 100K tokens (120%)");
    expect(html).toContain("Sending is blocked");
    expect(html).toContain("big.pdf (100K)");
    expect(html).toContain("Not in Context</span>");
    expect(html).toContain("Default Model GPT");
    expect(html).toContain("Search");
    expect(html).toContain("Schedules");
    expect(html).toContain('aria-label="Assistant Actions"');
    expect(html).toContain('role="tablist"');
    // Roving tab stops: only the selected tab is in the Tab order; arrows move between tabs.
    expect(html).toMatch(/id="persona-tab-chats" aria-selected="true"[^>]*tabindex="0"/);
    expect(html).toMatch(/id="persona-tab-persona" aria-selected="false"[^>]*tabindex="-1"/);
  });

  test("the files dialog lists each file with its switch and adds more", () => {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(keys.personaFiles(PERSONA), [
      file("big.pdf", 100_000, { mediaType: "application/pdf", pageCount: 33 }),
      file("notes.md", 20_000, { included: false, mediaType: "text/markdown" }),
    ]);
    const html = renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <FilePanel persona={details} />
        </MemoryRouter>
      </QueryClientProvider>
    );
    expect(html).toContain("PDF · 33 pages");
    expect(html).toContain("Include notes.md in context");
    expect(html).toContain("Upload Files");
  });

  test("the tabs follow the arrow keys, Home, and End, and wrap around", () => {
    const tabs = ["chats", "persona"] as const;
    expect(nextTab("ArrowRight", "chats", tabs)).toBe("persona");
    expect(nextTab("ArrowRight", "persona", tabs)).toBe("chats");
    expect(nextTab("ArrowLeft", "chats", tabs)).toBe("persona");
    expect(nextTab("Home", "persona", tabs)).toBe("chats");
    expect(nextTab("End", "chats", tabs)).toBe("persona");
    expect(nextTab("Enter", "chats", tabs)).toBeUndefined();
  });
});
