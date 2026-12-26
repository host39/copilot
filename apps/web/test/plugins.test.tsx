// Plugins on this device: the runtime with a real module (`echo.wat`), what their worker may call,
// the host that checks the file and stops one that breaks, what a browser remembers, and the
// screen that allows one. `scripts/tests/e2e.sh` runs a plugin in a real browser.

import type { PluginModule, PluginSummary, ToolServerResponse } from "@copilot/contracts";
import { afterEach, beforeEach, describe, expect, rs, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import { setServerUrl } from "@web/config";
import type { ProgramEvent } from "@web/devices/link";
import { allowedUrl, pluginFetch } from "@web/devices/plugin-fetch";
import { type PluginWorker, pluginHost } from "@web/devices/plugin-host";
import { type PluginRequest, parseRequest, run } from "@web/devices/plugin-runtime";
import { signIn, supportsSignIn, type Verification } from "@web/devices/plugin-sign-in";
import type { FromWorker, ToWorker } from "@web/devices/plugin-worker";
import {
  allowPlugin,
  forgetPlugins,
  GRANTS_QUERY,
  type Grant,
  listGrants,
  missingSecrets,
  origins,
  readSecret,
  usable,
  writeSecret,
} from "@web/devices/plugins";
import { allowSchema, DevicePlugin } from "@web/routes/settings/tool-server/plugin-panel";
import { renderToString } from "react-dom/server";

/** `echo.wat`: sends the answers it gets, `G` takes 262 MB, `R` sends random bytes, `T` traps. */
const ECHO = Uint8Array.from(
  atob(
    "AGFzbQEAAAABFwRgAn9/AGACf38Bf2ABfwF/YAN/f38AAjMDB2NvcGlsb3QEc2VuZAAAB2NvcGlsb3QHcmVxdWVzdAABB2NvcGlsb3QGcmFuZG9tAAADBAMCAAMFAwEAAQYHAX8BQYAICwdABAZtZW1vcnkCABBjb3BpbG90X2FsbG9jYXRlAAMPY29waWxvdF9yZWNlaXZlAAQOY29waWxvdF9hbnN3ZXIABQqFAQMLACMAIwAgAGokAAtuAQF/IAAtAAAhAiACQdQARgRAAAsgAkHHAEYEQEHoIEAAGg8LIAJB0gBGBEBBAEEIEAJBAEEAKQMAQsCAgYKEiJCgwACENwMAQQBBACkDAELfvv369evXr98AgzcDAEEAQQgQAA8LIAAgARABGgsIACABIAIQAAs="
  ),
  (character) => character.charCodeAt(0)
);
/** Waits until `list` has `count` entries. */
const filled = (list: unknown[], count = 1) =>
  rs.waitFor(() => expect(list.length).toBeGreaterThanOrEqual(count));

/** Browser storage; Node has none. */
class MemoryStorage {
  private items = new Map<string, string>();
  getItem = (key: string) => this.items.get(key) ?? null;
  setItem = (key: string, value: string) => void this.items.set(key, value);
  removeItem = (key: string) => void this.items.delete(key);
}

const AT = "2026-12-23T00:00:00Z";
const module: PluginModule = {
  sha256: "",
  size: ECHO.length,
  hosts: ["https://api.example.com"],
  address: "The address of your notes",
  secrets: [
    { name: "token", label: "Access Token", optional: false },
    { name: "code", label: "Code", optional: true },
  ],
  tools: [],
};
const grant: Grant = {
  serverId: "server",
  pluginId: "plugin",
  sha256: "",
  hosts: ["https://api.example.com"],
  address: "http://192.168.1.4:3000/notes",
};

beforeEach(async () => {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", ECHO));
  module.sha256 = Buffer.from(digest).toString("hex");
  grant.sha256 = module.sha256;
  rs.stubGlobal("localStorage", new MemoryStorage());
  rs.stubGlobal("isSecureContext", true);
  rs.stubGlobal("Worker", class {});
  await forgetPlugins().catch(() => undefined);
});

afterEach(() => {
  setServerUrl(undefined);
  resetTransport();
  rs.unstubAllGlobals();
});

describe("the runtime", () => {
  async function start(ask: (request: PluginRequest) => Promise<unknown>) {
    const sent: string[] = [];
    const failures: string[] = [];
    let running = 0;
    const receive = await run(ECHO, {
      send: (message) => sent.push(message),
      ask,
      busy: (on) => {
        running += on ? 1 : -1;
      },
      failed: (reason) => failures.push(String(reason)),
    });
    expect(running).toBe(0);
    return { sent, failures, receive };
  }

  test("answers requests with a value or an error", async () => {
    const { sent, receive } = await start(async (request) => {
      if (request.type === "read") return `the ${request.key}`;
      throw new Error("No.");
    });
    const requests = [
      '{"type":"read","key":"note"}',
      '{"type":"address"}',
      '{"type":"open","path":"/etc/passwd"}',
    ];
    for (const [index, request] of requests.entries()) {
      receive(request);
      await filled(sent, index + 1);
    }
    expect(sent.map((message) => JSON.parse(message))).toEqual([
      { value: "the note" },
      { error: "No." },
      { error: "Copilot does not know this request." },
    ]);
  });

  test("gives random bytes", async () => {
    const { sent, receive } = await start(async () => null);
    receive("R");
    receive("R");
    expect(sent[0]).toHaveLength(8);
    expect(sent[0]).not.toBe(sent[1]);
  });

  test("a module that breaks or takes too much memory gets nothing more", async () => {
    for (const last of ["T", "G"]) {
      const { sent, failures, receive } = await start(async () => null);
      receive(last);
      expect(failures).toHaveLength(1);
      receive("R");
      expect(sent).toEqual([]);
    }
  });

  test("limits the requests under way", async () => {
    const { sent, receive } = await start(() => new Promise(() => undefined));
    for (let count = 0; count < 33; count += 1) receive('{"type":"address"}');
    await filled(sent);
    expect(sent).toEqual(['{"error":"The plugin has too many requests under way."}']);
  });

  test("refuses requests that are not what they say", () => {
    for (const request of [
      null,
      { type: "read" },
      { type: "write", key: "x".repeat(513), value: "" },
      { type: "showCode", uri: "https://tasks.example.com/device", code: "bad code", seconds: 30 },
      { type: "commitSecret", key: "session", value: null },
      { type: "wait", seconds: -1 },
      { type: "wait", seconds: 901 },
      { type: "fetch", url: "https://api.example.com" },
      { type: "fetch", method: "GET", url: "https://api.example.com", headers: [["a"]] },
    ])
      expect(() => parseRequest(request)).toThrow();
  });
});

describe("the network of a plugin", () => {
  const allowed = ["https://api.example.com", "http://192.168.1.4:3000"];

  test("reaches the origins the user allowed, and no others", () => {
    expect(allowedUrl("https://api.example.com/v1?q=1", allowed).pathname).toBe("/v1");
    expect(allowedUrl("http://192.168.1.4:3000/a", allowed).port).toBe("3000");
    for (const url of [
      "http://api.example.com/",
      "https://api.example.com:8443/",
      "https://api.example.com.evil.example/",
      "https://api.example.com@evil.example/",
      "https://user:pass@api.example.com/",
      "https://evil.example/https://api.example.com",
      "http://192.168.1.4/",
      "/api/chats",
      "blob:https://api.example.com/id",
      "data:text/plain,a",
    ])
      expect(() => allowedUrl(url, allowed), url).toThrow("may not call");
  });

  test("sends no session, follows no redirect, and limits the answer", async () => {
    const request = {
      type: "fetch" as const,
      method: "POST",
      url: "https://api.example.com/v1",
      headers: [["x-key", "1"]] as [string, string][],
      body: btoa("hi"),
    };
    const calls: RequestInit[] = [];
    let answer: () => Response = () => new Response("yes", { status: 201 });
    rs.stubGlobal("fetch", async (_url: URL, init: RequestInit) => {
      calls.push(init);
      return answer();
    });
    expect(await pluginFetch(request, allowed)).toEqual({ status: 201, body: btoa("yes") });
    expect(calls[0]).toMatchObject({ credentials: "omit", redirect: "manual", method: "POST" });

    answer = () => Object.defineProperty(new Response(), "type", { value: "opaqueredirect" });
    await expect(pluginFetch(request, allowed)).rejects.toThrow("redirect");
    answer = () => new Response(new Uint8Array(8 * 1_024 * 1_024 + 1));
    await expect(pluginFetch(request, allowed)).rejects.toThrow("too large");
    answer = () => {
      throw new TypeError("Failed to fetch");
    };
    await expect(pluginFetch(request, allowed)).rejects.toThrow("cannot be reached");
  });
});

describe("the host", () => {
  function start(file: Uint8Array<ArrayBuffer> = ECHO) {
    const told: ToWorker[] = [];
    const events: ProgramEvent[] = [];
    let ended = 0;
    const worker: PluginWorker = {
      postMessage: (message) => told.push(message),
      terminate: () => {
        ended += 1;
      },
      onmessage: null,
      onerror: null,
    };
    setTransport({ server: () => "", token: () => null, fetch: async () => new Response(file) });
    const host = pluginHost(() => worker);
    const started = host.start("server", "session", (event) => events.push(event));
    const say = (data: FromWorker) => worker.onmessage?.({ data } as MessageEvent<FromWorker>);
    return { host, told, events, started, say, ended: () => ended };
  }

  test("runs the file the user allowed, with what it may call", async () => {
    await allowPlugin("Notes", grant);
    const { host, told, events, started, say, ended } = start();
    await filled(told);
    expect(told[0]).toMatchObject({
      type: "start",
      origins: ["https://api.example.com", "http://192.168.1.4:3000"],
    });
    say({ type: "started" });
    await started;
    await host.send("session", "one");
    expect(told[1]).toEqual({ type: "message", data: "one" });
    say({ type: "message", data: "two" });
    expect(events).toEqual([{ type: "message", data: "two" }]);

    await writeSecret("server", "token", "secret");
    say({ type: "ask", id: 1, request: { type: "readSecret", key: "token" } });
    await filled(told, 3);
    say({ type: "ask", id: 2, request: { type: "address" } });
    await filled(told, 4);
    expect(told.slice(2)).toEqual([
      { type: "answer", id: 1, value: "secret" },
      { type: "answer", id: 2, value: "http://192.168.1.4:3000/notes" },
    ]);
    await host.stop("session");
    expect(ended()).toBe(1);
  });

  test("a session on the device link cannot start or commit private sign-in", async () => {
    await allowPlugin("Notes", grant);
    const { told, started, say, host } = start();
    await filled(told);
    say({ type: "started" });
    await started;
    say({
      type: "ask",
      id: 1,
      request: {
        type: "showCode",
        uri: "https://sample.example/device",
        code: "TEST-CODE",
        seconds: 60,
      },
    });
    say({
      type: "ask",
      id: 2,
      request: { type: "commitSecret", key: "session", value: "ignored" },
    });
    say({ type: "ask", id: 3, request: { type: "elapsedMs" } });
    await filled(told, 4);
    expect(told.slice(1)).toEqual(
      [1, 2, 3].map((id) => ({ type: "answer", id, error: "Only available in plugin settings." }))
    );
    expect(await readSecret(grant.serverId, "session")).toBeNull();
    await host.stop("session");
  });

  test("refuses another file, and a plugin nobody allowed", async () => {
    await expect(start().started).rejects.toBe("unknown");
    await allowPlugin("Notes", grant);
    const changed = ECHO.slice();
    changed[changed.length - 1] ^= 1;
    const { told, started } = start(changed);
    await expect(started).rejects.toBe("unknown");
    expect(told).toEqual([]);
  });

  test("ends a plugin that fails, also before it started", async () => {
    await allowPlugin("Notes", grant);
    const first = start();
    await filled(first.told);
    first.say({ type: "failed", reason: "bad" });
    await expect(first.started).rejects.toBe("not_started");

    const second = start();
    await filled(second.told);
    second.say({ type: "started" });
    second.say({ type: "failed", reason: "trap" });
    second.say({ type: "message", data: "late" });
    expect(second.events).toEqual([{ type: "closed", reason: "exited" }]);
    expect(second.ended()).toBe(1);
  });

  test("ends a plugin that hangs", async () => {
    await allowPlugin("Notes", grant);
    const { told, started, say, events, ended } = start();
    await filled(told);
    say({ type: "started" });
    await started;
    rs.useFakeTimers();
    try {
      say({ type: "busy", running: true });
      rs.advanceTimersByTime(5_000);
      say({ type: "busy", running: false });
      rs.advanceTimersByTime(60_000);
      expect(ended()).toBe(0);
      say({ type: "busy", running: true });
      rs.advanceTimersByTime(10_000);
    } finally {
      rs.useRealTimers();
    }
    expect(events).toEqual([{ type: "closed", reason: "exited" }]);
  });
});

const listing: PluginSummary = {
  id: "plugin",
  repository: { url: "https://github.com/example/plugins" },
  plugin: {
    key: "notes",
    type: "wasm",
    name: "Notes",
    description: "Opens your notes.",
    version: "1.0.0",
    location: "notes.wasm",
    module,
  },
  toolServerId: "server",
  enabled: true,
  createdAt: AT,
  updatedAt: AT,
};

describe("what this device remembers", () => {
  test("a grant names one file, so an upgrade needs another", async () => {
    await allowPlugin("Notes", grant);
    expect(await listGrants()).toEqual([grant]);
    expect(origins(grant)).toEqual(["https://api.example.com", "http://192.168.1.4:3000"]);
    expect(usable([grant], [listing])).toEqual([grant]);
    const upgraded = { ...listing.plugin, module: { ...module, sha256: "0".repeat(64) } };
    expect(usable([grant], [{ ...listing, plugin: upgraded }])).toEqual([]);
    const wider = { ...module, hosts: [...module.hosts, "https://evil.example"] };
    const changed = { ...listing.plugin, module: wider };
    expect(usable([grant], [{ ...listing, plugin: changed }])).toEqual([]);
    expect(usable([grant], [])).toEqual([]);
  });

  test("a browser never stores a secret, and forgets all of it on sign-out", async () => {
    expect(await missingSecrets(undefined, module)).toEqual(["token", "code"]);
    await allowPlugin("Notes", grant);
    expect(await missingSecrets(grant, module)).toEqual(["token", "code"]);
    await writeSecret("server", "token", "very secret");
    expect(await missingSecrets(grant, module)).toEqual(["code"]);
    expect(await readSecret("other", "token")).toBeNull();
    expect(localStorage.getItem("copilot.plugins")).not.toContain("very secret");
    await forgetPlugins().catch(() => undefined);
    expect(await readSecret("server", "token")).toBeNull();
    expect(await listGrants()).toEqual([]);
  });
});

describe("the panel", () => {
  const server = {
    id: "server",
    name: "Notes",
    transport: "plugin",
    device: { name: null, online: false },
  } as unknown as ToolServerResponse;

  function render(grants: Grant[]) {
    const client = new QueryClient();
    client.setQueryData(keys.plugins, [listing]);
    client.setQueryData(GRANTS_QUERY, grants);
    return renderToString(
      <QueryClientProvider client={client}>
        <DevicePlugin server={server} />
      </QueryClientProvider>
    );
  }

  test("shows what the plugin may do before it is allowed", () => {
    const html = render([]);
    for (const text of [
      "Not Allowed",
      "https://api.example.com",
      module.sha256,
      "The address of your notes",
      "Access Token",
      "Your Copilot server delivers this page",
      "Allow on This Device",
    ])
      expect(html).toContain(text);
    expect(html).not.toContain("Forget on This Device");
  });

  test("an allowed one can be forgotten, an upgraded one asks again", () => {
    expect(render([grant])).toContain("Forget on This Device");
    expect(render([{ ...grant, sha256: "0" }])).toContain("The plugin was upgraded.");
  });

  test("plain http has no way to check a plugin", () => {
    rs.stubGlobal("isSecureContext", false);
    expect(render([])).toContain("not opened over HTTPS");
  });

  test("asks for the address and the secrets it does not have", () => {
    const parse = (address: string, token: string, missing: string[]) =>
      allowSchema(module, missing).safeParse({ address, "secret.token": token, "secret.code": "" });
    expect(parse("https://notes.example.com/", "x", ["token"]).data?.address).toBe(
      "https://notes.example.com"
    );
    expect(parse("notes", "x", []).success).toBe(false);
    expect(parse("https://notes.example.com", "", ["token"]).success).toBe(false);
    expect(parse("https://notes.example.com", "x", ["token", "code"]).success).toBe(true);
    expect(parse("https://notes.example.com", "", []).success).toBe(true);
    expect(
      allowSchema({ ...module, address: null, secrets: [] }, []).parse({ address: null })
    ).toEqual({ address: null });
  });
});

describe("private browser sign-in", () => {
  const site = "https://tasks.example.com";
  const page = {
    type: "showCode",
    uri: `${site}/device`,
    code: "TEST-CODE",
    seconds: 300,
  } as const;
  const save = { type: "commitSecret", key: "session", value: "new" } as const;

  async function start() {
    const approved = { ...grant, address: site };
    await allowPlugin("Tasks", approved);
    await writeSecret(grant.serverId, "session", "previous");
    const told: ToWorker[] = [];
    const shown: (Verification | undefined)[] = [];
    const controller = new AbortController();
    const worker: PluginWorker = {
      postMessage: (message) => told.push(message),
      terminate: rs.fn(),
      onmessage: null,
      onerror: null,
    };
    const settings = {
      show: (value?: Verification) => shown.push(value),
      signal: controller.signal,
    };
    setTransport({ server: () => "", token: () => null, fetch: async () => new Response(ECHO) });
    const begin = () => signIn(approved, settings, () => worker);
    const done = begin();
    await filled(told);
    const ask = (request: PluginRequest, id = 1) =>
      worker.onmessage?.({ data: { type: "ask", request, id } } as MessageEvent<FromWorker>);
    const reply = async (request: PluginRequest) => {
      const id = told.length;
      ask(request, id);
      await filled(told, id + 1);
      return told[id];
    };
    const end = async () => {
      ask({ type: "signInEnd" });
      const saved = await done;
      expect(worker.terminate).toHaveBeenCalledTimes(1);
      return { saved, value: await readSecret(grant.serverId, "session") };
    };
    return { approved, told, shown, controller, begin, ask, reply, end };
  }

  test("an existing plugin keeps its usual settings without a private action", async () => {
    const action = await start();
    expect(await supportsSignIn(action.approved)).toBe(false);
    await action.end();
    await expect(
      run(ECHO, { send: rs.fn(), ask: rs.fn(), busy: rs.fn(), failed: rs.fn() }, true)
    ).rejects.toThrow("no sign-in action");
  });

  test("only one action runs, restricted to the selected server and a single commit", async () => {
    const action = await start();
    expect(await action.begin()).toBe(false);
    expect(action.told[0]).toMatchObject({ type: "start", signIn: true, origins: [site] });
    expect(await action.reply({ type: "readSecret", key: "session" })).toMatchObject({
      value: "previous",
    });
    expect(await action.reply(save)).toMatchObject({ value: false });
    expect(await action.reply(page)).toMatchObject({ value: true });
    expect(action.shown).toEqual([{ uri: page.uri, code: page.code }]);
    expect(
      await action.reply({ type: "writeSecret", key: "session", value: "ignored" })
    ).toMatchObject({ error: "Refused." });
    expect(await action.reply(save)).toMatchObject({ value: true });
    expect(await action.reply({ ...save, value: "twice" })).toMatchObject({ value: false });
    expect(await action.end()).toEqual({ saved: true, value: "new" });
  });

  test("a different server or a credential-bearing verification link cannot be shown", async () => {
    for (const uri of [
      `${grant.hosts[0]}/device`,
      `${site}/device?code=private`,
      `${site}/device#private`,
      "https://user@tasks.example.com/device",
    ]) {
      const action = await start();
      await action.reply({ type: "readSecret", key: "session" });
      await action.reply({ ...page, uri });
      expect(action.shown.filter(Boolean)).toEqual([]);
      expect(await action.reply(save)).toMatchObject({ value: false });
      expect(await action.end()).toEqual({ saved: false, value: "previous" });
    }
  });

  test("cancel interrupts the wait and refuses a late grant", async () => {
    const action = await start();
    await action.reply({ type: "readSecret", key: "session" });
    await action.reply(page);
    const waiting = action.reply({ type: "wait", seconds: 60 });
    action.controller.abort();
    expect(await waiting).toMatchObject({ value: false });
    expect(await action.reply({ type: "elapsedMs" })).toMatchObject({ value: null });
    expect(await action.reply(save)).toMatchObject({ value: false });
    expect(await action.end()).toEqual({ saved: false, value: "previous" });
  });

  test("a wall clock reset cannot rewind polling time or extend an expired grant", async () => {
    const clock = rs.spyOn(performance, "now").mockReturnValue(12_345.5);
    const wall = rs.spyOn(Date, "now").mockReturnValue(1_000_000);
    try {
      const action = await start();
      const elapsed = parseRequest({ type: "elapsedMs" });
      expect(await action.reply(elapsed)).toMatchObject({ value: 0 });
      await action.reply({ type: "readSecret", key: "session" });
      await action.reply(page);
      wall.mockReturnValue(500_000);
      clock.mockReturnValue(17_345.75);
      expect(await action.reply(elapsed)).toMatchObject({ value: 5_000 });
      clock.mockReturnValue(312_345.5);
      expect(await action.reply(elapsed)).toMatchObject({ value: null });
      expect(await action.reply(save)).toMatchObject({ value: false });
      expect(await action.end()).toEqual({ saved: false, value: "previous" });
    } finally {
      wall.mockRestore();
      clock.mockRestore();
    }
  });

  test("an expired code cannot replace a session, even if timers were suspended", async () => {
    const action = await start();
    await action.reply({ type: "readSecret", key: "session" });
    await action.reply(page);
    const now = Date.now();
    const clock = rs.spyOn(Date, "now").mockReturnValue(now + 300_001);
    try {
      expect(await action.reply(save)).toMatchObject({ value: false });
    } finally {
      clock.mockRestore();
    }
    expect(await action.end()).toEqual({ saved: false, value: "previous" });
  });

  test("a newer secret or a different approved address wins over pending sign-in", async () => {
    for (const change of ["session", "address"]) {
      const action = await start();
      await action.reply({ type: "readSecret", key: "session" });
      await action.reply(page);
      if (change === "session") await writeSecret(grant.serverId, "session", "other");
      else await allowPlugin("Tasks", { ...action.approved, address: `${site}/other` });
      expect(await action.reply(save)).toMatchObject({ value: false });
      expect(await action.end()).toEqual({
        saved: false,
        value: change === "session" ? "other" : "previous",
      });
    }
  });

  test("an ordinary write in progress wins over the browser commit", async () => {
    const action = await start();
    await action.reply({ type: "readSecret", key: "session" });
    await action.reply(page);
    const editing = writeSecret(grant.serverId, "session", "from settings");
    const committing = action.reply(save);
    await editing;
    expect(await committing).toMatchObject({ value: false });
    expect(await action.end()).toEqual({ saved: false, value: "from settings" });
  });

  test("a tab awaiting the latest secret cannot commit or start another sign-in", async () => {
    const action = await start();
    await action.reply({ type: "readSecret", key: "session" });
    await action.reply(page);
    // A second tab has committed, but its BroadcastChannel message is still in transit.
    const marker = "copilot.plugins.revision.server";
    expect(localStorage.getItem(marker)).toMatch(/^[a-f0-9-]{36}$/);
    localStorage.setItem(marker, crypto.randomUUID());
    expect(await action.reply(save)).toMatchObject({ value: false });
    expect(await action.end()).toEqual({ saved: false, value: "previous" });
    expect(await action.begin()).toBe(false);
  });

  test("a browser without Web Locks can use ordinary secrets only", async () => {
    rs.stubGlobal("navigator", {});
    const approved = { ...grant, address: site };
    await allowPlugin("Tasks", approved);
    await writeSecret(grant.serverId, "session", "previous");
    expect(await readSecret(grant.serverId, "session")).toBe("previous");
    const settings = { show: rs.fn(), signal: new AbortController().signal };
    expect(await signIn(approved, settings)).toBe(false);
    expect(settings.show).not.toHaveBeenCalled();
  });

  test("switching the native Copilot server stops even an identical approved plugin", async () => {
    const invoke = rs.fn(async (command: string) => {
      if (command === "plugin:modules|list") return [{ ...grant, address: site }];
      if (command === "plugin:modules|read_secret") return "previous";
      return true;
    });
    rs.stubGlobal("isTauri", true);
    rs.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
    const first = "https://first.example";
    setServerUrl(first);
    const action = await start();
    await action.reply({ type: "readSecret", key: "session" });
    await action.reply(page);
    invoke.mockClear();
    setServerUrl("https://second.example");
    const fetch: PluginRequest = {
      type: "fetch",
      method: "GET",
      url: site,
      headers: [],
      body: null,
    };
    expect(await action.reply(fetch)).toMatchObject({ error: "Refused." });
    expect(await action.reply({ type: "readSecret", key: "session" })).toMatchObject({
      error: "Refused.",
    });
    expect(await action.reply(save)).toMatchObject({ error: "Refused." });
    expect(invoke).not.toHaveBeenCalled();
    setServerUrl(first);
    expect(await action.reply(save)).toMatchObject({ value: false });
    expect(await action.end()).toEqual({ saved: false, value: "previous" });
  });
});
