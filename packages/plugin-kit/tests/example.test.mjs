import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { start } from "./host.mjs";

const module = await readFile(process.env.PLUGIN_MODULE);
const tools = JSON.parse(await readFile(new URL("../example/tools.json", import.meta.url)));

/** An MCP client of a fresh example whose requests go to `answer`. */
async function client(answer) {
  const waiting = new Map();
  const receive = await start(module, answer, (reply) => {
    waiting.get(reply.id)(reply);
    waiting.delete(reply.id);
  });
  let id = 0;
  const ask = (method, params) =>
    new Promise((resolve) => {
      waiting.set(++id, resolve);
      receive({ jsonrpc: "2.0", id, method, params });
    });
  const call = async (name, args) => {
    const { result } = await ask("tools/call", { name, arguments: args });
    return [result.content[0].text, result.isError];
  };
  return { ask, call, receive, waiting };
}

test("imports only what Copilot gives it", async () => {
  const imports = WebAssembly.Module.imports(await WebAssembly.compile(module));
  for (const { module: from, name } of imports) {
    assert.equal(from, "copilot");
    assert.ok(["send", "request", "now", "random"].includes(name), name);
  }
});

test("answers as an MCP server", async () => {
  const { ask } = await client();
  assert.deepEqual((await ask("server/discover", {})).result.supportedVersions, ["2026-07-28"]);
  assert.deepEqual((await ask("tools/list", {})).result.tools, tools);
  assert.equal((await ask("initialize", {})).error.code, -32601);
  assert.equal((await ask("tools/call", {})).error.code, -32602);
});

test("keeps a note in its storage", async () => {
  const stored = new Map();
  const { call } = await client(({ type, key, value }) =>
    type === "write" ? void stored.set(key, value) : stored.get(key)
  );
  assert.deepEqual(await call("read_note", {}), ["There is no note.", false]);
  assert.deepEqual(await call("save_note", { text: "Größe 👋" }), ["Saved.", false]);
  assert.deepEqual(await call("read_note", {}), ["Größe 👋", false]);
  assert.deepEqual(await call("save_note", {}), ["text is missing.", true]);
});

test("calls overlap, and a refused request is the tool's error", async () => {
  const { call } = await client(async ({ url }) => {
    if (url.endsWith("/slow")) await new Promise((resolve) => setTimeout(resolve, 20));
    if (url.endsWith("/refused")) throw new Error("The user did not allow this host.");
    return { status: 200, body: btoa(url) };
  });
  const order = [];
  const read = async (path) => {
    const result = await call("read_page", { path });
    order.push(path);
    return result;
  };
  const [slow, fast, refused] = await Promise.all([read("slow"), read("fast"), read("refused")]);
  assert.deepEqual(slow, ["https://example.com/slow", false]);
  assert.deepEqual(fast, ["https://example.com/fast", false]);
  assert.deepEqual(refused, ["The user did not allow this host.", true]);
  assert.equal(order.at(-1), "slow");
});

test("calls the user's own server with their token", async () => {
  const kept = { address: "http://192.168.1.4/pages", readSecret: "opensesame" };
  const { call } = await client(({ type, url, headers }) =>
    type === "fetch" ? { status: 200, body: btoa(`${url} ${headers[1]}`) } : kept[type]
  );
  assert.deepEqual(await call("read_own_page", { path: "hello" }), [
    "http://192.168.1.4/pages/hello authorization,Bearer opensesame",
    false,
  ]);
  delete kept.readSecret;
  assert.deepEqual(await call("read_own_page", { path: "hello" }), [
    "Enter the token first.",
    true,
  ]);
});

test("a cancelled call is not answered", async () => {
  let release;
  const { ask, call, receive, waiting } = await client(({ type }) =>
    type === "fetch" ? new Promise((resolve) => (release = resolve)) : null
  );
  ask("tools/call", { name: "read_page", arguments: { path: "slow" } });
  await new Promise(setImmediate);
  receive({ jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: 1 } });
  release({ status: 200, body: "" });
  assert.deepEqual(await call("read_note", {}), ["There is no note.", false]);
  assert.ok(waiting.has(1));
});
