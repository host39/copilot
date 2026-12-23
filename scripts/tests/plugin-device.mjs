// A device with the example plugin (packages/plugin-kit/example), for scripts/tests/smoke.sh:
// publishes it as a repository, installs it, and answers its tools over the device link, as an
// app does. Writes the tool server's id to its standard output once it is linked, then runs until
// it is stopped.
//
// Environment: API (the API's origin), TOKEN (a session's), MODULE (the built module), PORT (of
// the repository).

import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { start } from "../../packages/plugin-kit/tests/host.mjs";

const { API, TOKEN, MODULE, PORT } = process.env;
const tools = new URL("../../packages/plugin-kit/example/tools.json", import.meta.url);
const file = await readFile(MODULE);
const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");

const manifest = JSON.stringify({
  schemaVersion: 1,
  plugins: [
    {
      id: "example",
      type: "wasm",
      name: "Example",
      description: "Keeps a note on the device.",
      path: "example.wasm",
      sha256: digest(file),
      size: file.length,
      hosts: ["https://example.com"],
      tools: JSON.parse(await readFile(tools)),
    },
  ],
});
const files = { "/copilot-plugins.json": manifest, "/example.wasm": file };
createServer((request, response) => {
  const found = files[request.url];
  response.writeHead(found ? 200 : 404).end(found);
}).listen(PORT, "127.0.0.1");

async function call(path, body) {
  const response = await fetch(`${API}/api${path}`, {
    method: body ? "POST" : "GET",
    headers: { authorization: `Bearer ${TOKEN}`, "content-type": "application/json" },
    body: body && JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`${path}: ${response.status} ${await response.text()}`);
  return response;
}
const send = async (path, body) => (await (await call(path, body)).json()).data;

const url = `http://127.0.0.1:${PORT}`;
const source = await send("/plugin-sources", { kind: "repository", link: { url } });
const plugin = {
  sourceId: source.id,
  repository: source.catalogs[0].repository,
  key: "example",
};
const review = await send("/plugins/review", plugin);
const installed = await send("/plugins", { ...plugin, digest: review.digest });

const module = Buffer.from(await (await call(`/plugins/${installed.id}/module`)).arrayBuffer());
if (digest(module) !== review.plugin.module.sha256)
  throw new Error("The module is not the reviewed one.");

const storage = new Map();
const answer = ({ type, key, value }) => {
  if (type === "read") return storage.get(key);
  if (type === "write") return void storage.set(key, value);
  throw new Error(`This device has no ${type}.`);
};

const sessions = new Map();
let link;
async function open(sessionId) {
  let posted = Promise.resolve();
  const reply = (message) => {
    const body = { type: "message", sessionId, data: JSON.stringify(message) };
    posted = posted.then(() => call(`/devices/links/${link}/replies`, body));
  };
  return start(module, answer, reply);
}

const events = await call(`/devices/link?servers=${installed.toolServerId}`);
let buffered = "";
for await (const chunk of events.body.pipeThrough(new TextDecoderStream())) {
  buffered += chunk;
  const lines = buffered.split("\n");
  buffered = lines.pop();
  for (const line of lines.filter((line) => line.startsWith("data:"))) {
    const event = JSON.parse(line.slice("data:".length));
    if (event.type === "linked") {
      link = event.linkId;
      process.stdout.write(`${installed.toolServerId}\n`);
    } else if (event.type === "open") sessions.set(event.sessionId, open(event.sessionId));
    else if (event.type === "message")
      (await sessions.get(event.sessionId))?.(JSON.parse(event.data));
    else if (event.type === "close") sessions.delete(event.sessionId);
  }
}
