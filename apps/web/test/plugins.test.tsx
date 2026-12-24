// Plugins on this device: the runtime with a real module (`echo.wat`), what their worker may call,
// the host that checks the file and stops one that breaks, what a browser remembers, and the
// screen that allows one. `scripts/tests/e2e.sh` runs a plugin in a real browser.

import type { PluginModule, PluginSummary, ToolServerResponse } from "@copilot/contracts";
import { afterEach, beforeEach, describe, expect, rs, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { resetTransport, setTransport } from "@web/api/client";
import { keys } from "@web/api/routes/keys";
import type { ProgramEvent } from "@web/devices/link";
import { allowedUrl, pluginFetch } from "@web/devices/plugin-fetch";
import { type PluginWorker, pluginHost } from "@web/devices/plugin-host";
import { type PluginRequest, parseRequest, run } from "@web/devices/plugin-runtime";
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
