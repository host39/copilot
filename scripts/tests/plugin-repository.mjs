// A repository with the plugin kit's example, and the user's own app that the example calls, on
// PORT. MODULE is the built example.

import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";

const { MODULE, PORT } = process.env;
const tools = new URL("../../packages/plugin-kit/example/tools.json", import.meta.url);
const file = await readFile(MODULE);

const manifest = JSON.stringify({
  schemaVersion: 1,
  plugins: [
    {
      id: "example",
      type: "wasm",
      name: "Example",
      description: "Keeps a note on the device.",
      path: "example.wasm",
      sha256: createHash("sha256").update(file).digest("hex"),
      size: file.length,
      hosts: ["https://example.com"],
      address: "The address of your pages",
      secrets: [{ name: "token", label: "Access Token" }],
      tools: JSON.parse(await readFile(tools)),
    },
  ],
});
const files = { "/copilot-plugins.json": manifest, "/example.wasm": file };

createServer((request, response) => {
  if (files[request.url]) {
    response.end(files[request.url]);
    return;
  }
  // The app, which lets Copilot's page call it.
  response.setHeader("access-control-allow-origin", "*");
  response.setHeader("access-control-allow-headers", "authorization");
  if (request.method === "OPTIONS") response.writeHead(204).end();
  else if (request.url === "/pages/hello" && request.headers.authorization === "Bearer opensesame")
    response.end("Hello from your own server.");
  else response.writeHead(403).end();
}).listen(PORT, "127.0.0.1");
