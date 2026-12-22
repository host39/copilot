// Requests of the native apps: what goes to the shell's `api` command and the answer it streams
// back. The command itself is tested in packages/native.

import { afterEach, beforeEach, describe, expect, rs, test } from "@rstest/core";
import { apiRequest, isAbort, resetTransport } from "@web/api/client";
import { clearToken, setToken } from "@web/auth/token";
import { serverUrl, setServerUrl } from "@web/config";
import { startNative } from "@web/native";
import { nativeFetch } from "@web/native-fetch";

type Call = { command: string; body: unknown; headers: Record<string, string> };
type Answer = (call: Call, send: (message: unknown) => void) => unknown;

const shell = rs.hoisted(() => ({
  native: true,
  channels: new Map<string, { onmessage: (message: unknown) => void }>(),
}));

let calls: Call[] = [];
let answer: Answer;

rs.mock("@tauri-apps/api/core", () => ({
  isTauri: () => shell.native,
  invoke: (command: string, body: unknown, options?: { headers: Record<string, string> }) =>
    receive(command, body, options?.headers ?? {}),
  Channel: class {
    id = shell.channels.size + 1;
    onmessage: (message: unknown) => void = () => {};
    constructor() {
      shell.channels.set(this.toJSON(), this);
    }
    toJSON() {
      return `__CHANNEL__:${this.id}`;
    }
  },
}));

async function receive(command: string, body: unknown, headers: Record<string, string>) {
  const call = { command, body, headers };
  calls.push(call);
  if (command !== "api") return undefined;
  const channel = shell.channels.get(headers["x-channel"] ?? "");
  return answer(call, (message) => channel?.onmessage(message));
}

const bytes = (text: string) => new TextEncoder().encode(text);
const JSON_HEAD = { status: 200, headers: [["content-type", "application/json"]] };

beforeEach(() => {
  calls = [];
  shell.native = true;
  answer = (_, send) => {
    send(bytes('{"data":{"server":"https://copilot.example"}}').buffer);
    send(true);
    return JSON_HEAD;
  };
});

afterEach(() => {
  clearToken();
  setServerUrl(undefined);
  resetTransport();
});

describe("native requests", () => {
  test("the app says at the start which server it is connected to", async () => {
    await startNative();
    expect(calls[0]?.headers["x-path"]).toBe("/app");
    expect(serverUrl()).toBe("https://copilot.example");
  });

  test("web builds ask nobody", async () => {
    shell.native = false;
    await startNative();
    expect(calls).toEqual([]);
  });

  test("carry the method, path, session, and body", async () => {
    await startNative();
    setToken("token");
    answer = () => ({ status: 204, headers: [] });
    await apiRequest("/chats", { method: "POST", body: { a: 1 }, query: { q: "ä b" } });
    const call = calls[1];
    expect(call?.headers).toMatchObject({
      "x-method": "POST",
      "x-path": "/api/chats?q=%C3%A4+b",
      authorization: "Bearer token",
      "x-accept": "application/json",
      "x-type": "application/json",
    });
    expect(call?.headers["x-request-id"]).toHaveLength(36);
    expect(new TextDecoder().decode(call?.body as ArrayBuffer)).toBe('{"a":1}');
  });

  test("a form goes out as bytes with its boundary", async () => {
    answer = () => ({ status: 204, headers: [] });
    const form = new FormData();
    form.append("file", new Blob(["the plan"]), "plan.txt");
    await nativeFetch("/api/files", { method: "POST", body: form });
    const type = calls[0]?.headers["x-type"] ?? "";
    const boundary = /^multipart\/form-data; ?boundary=(.+)$/.exec(type)?.[1];
    expect(boundary).toBeDefined();
    const sent = new TextDecoder().decode(calls[0]?.body as ArrayBuffer);
    expect(sent).toContain(boundary);
    expect(sent).toContain("the plan");
  });

  test("a body streams piece by piece, also as Android's lists of numbers", async () => {
    let send: (message: unknown) => void = () => {};
    answer = (_, sender) => {
      send = sender;
      return { status: 200, headers: [["content-type", "text/event-stream"]] };
    };
    const response = await nativeFetch("/api/chats/1/stream");
    const reader = response.body?.getReader();
    send(bytes("one").buffer);
    expect(new TextDecoder().decode((await reader?.read())?.value)).toBe("one");
    send([...bytes("two")]);
    expect(new TextDecoder().decode((await reader?.read())?.value)).toBe("two");
    send(true);
    expect((await reader?.read())?.done).toBe(true);
  });

  test("a body that breaks off fails", async () => {
    answer = (_, send) => {
      send(bytes("half").buffer);
      send(false);
      return JSON_HEAD;
    };
    await expect((await nativeFetch("/api/chats")).text()).rejects.toThrow("broke off");
  });

  test("stopping a stream cancels the request", async () => {
    const controller = new AbortController();
    answer = () => JSON_HEAD;
    const response = await nativeFetch("/api/events", { signal: controller.signal });
    const text = response.text().catch((error: unknown) => error);
    controller.abort();
    expect(isAbort(await text)).toBe(true);
    expect(calls[1]).toMatchObject({ command: "cancel", body: { id: shell.channels.size } });
  });

  test("a request stopped before its answer is cancelled too", async () => {
    const controller = new AbortController();
    let fail: (reason: string) => void = () => {};
    answer = () =>
      new Promise((_, reject) => {
        fail = reject;
      });
    const asked = nativeFetch("/api/chats", { signal: controller.signal }).catch(
      (error: unknown) => error
    );
    await new Promise((resolve) => setTimeout(resolve, 5));
    controller.abort();
    fail("The request was cancelled.");
    expect(isAbort(await asked)).toBe(true);
    expect(calls.map((call) => call.command)).toEqual(["api", "cancel"]);
  });
});
