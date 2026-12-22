// Tool servers on this computer: the link that starts, feeds, and stops their programs, adding one
// from the app, and what the screens show here and elsewhere. The app's `programs` plugin is a
// fake; the real one is tested in apps/deb.

import type {
  DeviceEvent,
  DeviceReply,
  ToolServerResponse,
  UserResponse,
} from "@copilot/contracts";
import { afterEach, beforeEach, describe, expect, rs, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ApiError, resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import { clearToken, setToken } from "@web/auth/token";
import { type Host, type ProgramEvent, relay, runDeviceLink } from "@web/devices/link";
import { type LocalProgram, PROGRAMS_KEY, removeProgram } from "@web/devices/programs";
import path from "@web/routes/path";
import {
  addDeviceServer,
  deviceProgramSchema,
  deviceServerSchema,
  REFUSED,
  saveDeviceProgram,
} from "@web/routes/settings/tool-server/device";
import ToolServerPage from "@web/routes/settings/tool-server/page";
import ToolServersPage from "@web/routes/settings/tool-servers/page";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

type Invoke = (command: string, args: Record<string, unknown>) => Promise<unknown>;

const { native, invoke } = rs.hoisted(() => ({
  native: { on: true },
  invoke: rs.fn<Invoke>(),
}));
rs.mock("@tauri-apps/api/core", () => ({
  isTauri: () => native.on,
  invoke,
  Channel: class {
    constructor(public onmessage: (event: unknown) => void) {}
  },
}));

const AT = "2026-12-22T10:00:00Z";
const ID = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";
const LINK = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708201";
const A = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f70820a";
const B = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f70820b";
const ORIGIN = "https://copilot.example.com";

const server: ToolServerResponse = {
  id: ID,
  name: "Files",
  slug: "files",
  transport: "device",
  url: null,
  stdio: null,
  device: { name: "laptop", online: true },
  approval: "ask",
  toolModes: {},
  enabled: true,
  credentials: "missing",
  authMode: "none",
  oauth: null,
  protocolVersion: null,
  tools: [],
  toolsFetchedAt: AT,
  reviewRequired: false,
  shared: null,
  access: "owner",
  createdAt: AT,
  updatedAt: AT,
};

const program: LocalProgram = {
  serverId: ID,
  command: "npx",
  args: ["-y", "files mcp"],
  envNames: ["API_KEY"],
};

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });

/** Lets every settled promise run on. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

beforeEach(() => {
  native.on = true;
  invoke.mockReset();
  const stored = new Map([["copilot.server-url", ORIGIN]]);
  rs.stubGlobal("localStorage", {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
    removeItem: (key: string) => stored.delete(key),
  });
});

afterEach(() => {
  clearToken();
  resetTransport();
  rs.unstubAllGlobals();
});

describe("the relay", () => {
  function start(post = async (_reply: DeviceReply): Promise<unknown> => undefined) {
    const calls: string[] = [];
    const emit = new Map<string, (event: ProgramEvent) => void>();
    const starts = new Map<string, () => void>();
    const host: Host = {
      start: (serverId, session, onEvent) => {
        calls.push(`start ${serverId === ID ? "files" : serverId} ${session}`);
        emit.set(session, onEvent);
        if (serverId === "missing") return Promise.reject("not_found");
        return new Promise<void>((resolve) => starts.set(session, resolve));
      },
      send: async (session, data) => calls.push(`send ${session} ${data}`),
      stop: async (session) => calls.push(`stop ${session}`),
    };
    const posted: [string, DeviceReply][] = [];
    const link = relay(host, async (linkId, reply) => {
      posted.push([linkId, reply]);
      return post(reply);
    });
    const events = (...all: DeviceEvent[]) => all.forEach(link.handle);
    events({ type: "linked", linkId: LINK });
    return { calls, emit, starts, posted, events, link };
  }

  test("feeds a program in order, once it started, and stops it", async () => {
    const { calls, starts, events } = start();
    events(
      { type: "open", sessionId: A, serverId: ID },
      { type: "message", sessionId: A, data: "one" },
      { type: "message", sessionId: A, data: "two" },
      { type: "close", sessionId: A },
      { type: "message", sessionId: A, data: "late" }
    );
    await settle();
    expect(calls).toEqual([`start files ${A}`]);
    starts.get(A)?.();
    await settle();
    expect(calls).toEqual([`start files ${A}`, `send ${A} one`, `send ${A} two`, `stop ${A}`]);
  });

  test("posts a program's lines one at a time, and its end last", async () => {
    const release: (() => void)[] = [];
    const { emit, starts, posted, events } = start(
      () => new Promise<void>((resolve) => release.push(resolve))
    );
    events({ type: "open", sessionId: A, serverId: ID });
    starts.get(A)?.();
    emit.get(A)?.({ type: "message", data: "one" });
    emit.get(A)?.({ type: "message", data: "two" });
    emit.get(A)?.({ type: "closed", reason: "exited" });
    await settle();
    expect(posted).toEqual([[LINK, { type: "message", sessionId: A, data: "one" }]]);
    release[0]?.();
    await settle();
    release[1]?.();
    await settle();
    expect(posted.slice(1)).toEqual([
      [LINK, { type: "message", sessionId: A, data: "two" }],
      [LINK, { type: "closed", sessionId: A, reason: "exited" }],
    ]);
  });

  test("says why a program did not start", async () => {
    const { posted, events } = start();
    events({ type: "open", sessionId: A, serverId: "missing" });
    await settle();
    expect(posted).toEqual([[LINK, { type: "closed", sessionId: A, reason: "not_found" }]]);
  });

  test("a session the server no longer has ends its program, and only that one", async () => {
    const { calls, emit, starts, posted, events, link } = start(async (reply) => {
      if (reply.sessionId === A) throw new ApiError(404, { error: "gone", code: "NOT_FOUND" });
    });
    for (const id of [A, B]) {
      events({ type: "open", sessionId: id, serverId: ID });
      starts.get(id)?.();
    }
    emit.get(A)?.({ type: "message", data: "one" });
    emit.get(A)?.({ type: "message", data: "two" });
    emit.get(B)?.({ type: "message", data: "three" });
    await settle();
    expect(posted.map(([, reply]) => reply.sessionId).sort()).toEqual([A, B]);
    expect(calls.filter((call) => call.startsWith("stop"))).toEqual([`stop ${A}`]);
    link.end();
    await settle();
    expect(calls.filter((call) => call.startsWith("stop"))).toEqual([`stop ${A}`, `stop ${B}`]);
  });
});

/** Answers a link request with an open stream that says `linked`; aborting the request ends it. */
function linkStream(signal?: AbortSignal | null): Response {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      const event = JSON.stringify({ type: "linked", linkId: LINK });
      controller.enqueue(new TextEncoder().encode(`data: ${event}\n\n`));
      signal?.addEventListener("abort", () => {
        try {
          controller.close();
        } catch {
          // Cancelled by its reader.
        }
      });
    },
  });
  return new Response(body, { headers: { "Content-Type": "text/event-stream" } });
}

describe("the link", () => {
  test("opens with the saved programs, and again when they change", async () => {
    let programs: LocalProgram[] = [];
    invoke.mockImplementation(async (command) =>
      command === "plugin:programs|list" ? programs : undefined
    );
    const urls: string[] = [];
    setTransport({
      fetch: async (url, init) => {
        urls.push(url);
        return linkStream(init?.signal);
      },
    });
    const controller = new AbortController();
    const running = runDeviceLink(controller.signal, () => undefined);
    await settle();
    expect(urls).toEqual([]);

    programs = [program, { ...program, serverId: A }];
    await removeProgram("another");
    await settle();
    expect(urls).toEqual([`${ORIGIN}/api/devices/link?servers=${ID},${A}`]);
    expect(invoke).toHaveBeenCalledWith("plugin:programs|list", { origin: ORIGIN });

    programs = [program];
    await removeProgram(A);
    await settle();
    expect(urls.slice(1)).toEqual([`${ORIGIN}/api/devices/link?servers=${ID}`]);
    controller.abort();
    await running;
  });

  test("ends with the session", async () => {
    invoke.mockResolvedValue([program]);
    setTransport({ fetch: async () => json({ error: "Sign in.", code: "UNAUTHORIZED" }, 401) });
    await runDeviceLink(new AbortController().signal, () => undefined);
  });
});

const input = {
  name: "Files",
  slug: "",
  approval: "ask",
  command: " npx ",
  args: "-y\nfiles mcp\n",
  envRows: [{ id: 1, name: "API_KEY", value: "secret" }],
};

describe("adding a program on this computer", () => {
  /** Answers the API and the app; returns what they were asked. */
  function serve(allowed: boolean) {
    const requests: [string, string, unknown][] = [];
    setTransport({
      fetch: async (url, init) => {
        const method = init?.method ?? "GET";
        if (url.includes("/devices/link")) return linkStream(init?.signal);
        requests.push([method, url.slice(ORIGIN.length), JSON.parse(String(init?.body ?? "null"))]);
        if (method === "DELETE") return new Response(null, { status: 204 });
        const changes = { added: [], removed: [], changed: [] };
        return json({ data: url.endsWith("/test") ? { server, changes } : server });
      },
    });
    invoke.mockImplementation(async (command) => {
      switch (command) {
        case "plugin:programs|computer":
          return "laptop";
        case "plugin:programs|save":
          return allowed;
        default:
          return [program];
      }
    });
    return requests;
  }

  test("the server never gets the program, the app does", async () => {
    const requests = serve(true);
    const controller = new AbortController();
    const running = runDeviceLink(controller.signal, () => undefined);
    const added = await addDeviceServer(deviceServerSchema.parse(input));
    controller.abort();
    await running;
    expect(added.test).toBeDefined();
    expect(requests).toEqual([
      [
        "POST",
        "/api/tool-servers",
        { name: "Files", approval: "ask", headers: {}, transport: "device", device: "laptop" },
      ],
      ["POST", `/api/tool-servers/${ID}/test`, null],
    ]);
    expect(invoke).toHaveBeenCalledWith("plugin:programs|save", {
      origin: ORIGIN,
      program: {
        serverId: ID,
        name: "Files",
        command: "npx",
        args: ["-y", "files mcp"],
        env: { API_KEY: "secret" },
      },
    });
  });

  test("a refused program leaves no server behind", async () => {
    const requests = serve(false);
    await expect(addDeviceServer(deviceServerSchema.parse(input))).rejects.toThrow(REFUSED);
    expect(requests.map(([method, url]) => `${method} ${url}`)).toEqual([
      "POST /api/tool-servers",
      `DELETE /api/tool-servers/${ID}`,
    ]);
  });

  test("a change names the computer again, and keeps the variables unless told", async () => {
    const requests = serve(true);
    const next = deviceProgramSchema(false).parse({ ...input, envRows: [] });
    expect(next).toEqual({ command: "npx", args: ["-y", "files mcp"] });
    expect(deviceProgramSchema(true).parse({ ...input, envRows: [] }).env).toEqual({});
    await saveDeviceProgram(server, next);
    expect(requests).toEqual([["PATCH", `/api/tool-servers/${ID}`, { device: "laptop" }]]);
  });

  test("a name is enough, but not an empty one", () => {
    expect(deviceServerSchema.safeParse({ ...input, command: " " }).success).toBe(false);
  });
});

describe("the screens", () => {
  const user: UserResponse = {
    id: "0195d6a4-1b2c-7d3e-8f40-123456789abd",
    username: "root",
    displayName: "Root",
    role: "administrator",
    disabled: false,
    pending: false,
    createdAt: AT,
    updatedAt: AT,
  };

  function render(entry: string, data: [readonly unknown[], unknown][]) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    for (const [key, value] of data) client.setQueryData(key, value);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[entry]}>
          <Routes>
            <Route path={path.toolServers} element={<ToolServersPage />} />
            <Route path={path.toolServerNew} element={<ToolServerPage />} />
            <Route path={path.toolServer} element={<ToolServerPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  test("only the Linux app offers a program on this computer", () => {
    const data: [readonly unknown[], unknown][] = [[keys.capabilities, { stdioServers: false }]];
    expect(render(path.toolServerNew, data)).toContain("Program on This Computer");
    native.on = false;
    expect(render(path.toolServerNew, data)).not.toContain("Program on This Computer");
  });

  test("the list names the computer and says when it is away", () => {
    const html = render(path.toolServers, [
      [keys.toolServers, [{ ...server, device: { name: "laptop", online: false } }]],
    ]);
    expect(html).toContain("On laptop");
    expect(html).toContain("Not Connected");
  });

  test("the program shows on its own computer, and nowhere else", () => {
    const data: [readonly unknown[], unknown][] = [
      [keys.toolServer(ID), server],
      [PROGRAMS_KEY, [program]],
    ];
    const here = render(`/settings/tools/${ID}`, data);
    expect(here).toContain("npx -y &#x27;files mcp&#x27;");
    expect(here).toContain("Save Program");
    expect(here).not.toContain("Authentication");
    native.on = false;
    const away = render(`/settings/tools/${ID}`, data.slice(0, 1));
    expect(away).toContain("Connected");
    expect(away).toContain("kept on that computer only");
    expect(away).not.toContain("Save Program");
  });
});
