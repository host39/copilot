import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { start } from "./host.mjs";

const bytes = await readFile(process.env.SIGN_IN_MODULE);

for (const canceled of [false, true]) {
  test(`private sign-in, canceled: ${canceled}`, { timeout: 2000 }, async () => {
    const requests = [];
    const end = Promise.withResolvers();
    await start(
      bytes,
      (request) => {
        requests.push(request);
        if (request.type === "elapsedMs") return 0;
        if (request.type === "signInEnd") end.resolve();
        return request.type === "wait" ? !canceled : true;
      },
      () => assert.fail("private data went to MCP"),
      true
    );
    await end.promise;
    assert.deepEqual(requests, [
      { type: "readSecret", key: "session" },
      { type: "elapsedMs" },
      { type: "showCode", uri: "https://sample.example/device", code: "TEST-CODE", seconds: 300 },
      { type: "wait", seconds: 5 },
      ...(canceled ? [] : [{ type: "commitSecret", key: "session", value: "fixture" }]),
      { type: "signInEnd" },
    ]);
  });
}
