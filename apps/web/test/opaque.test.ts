// Password sign-in with OPAQUE against the server half of the same library: the messages the app
// sends open on the server, and no request carries a password.

import { bindToServer } from "@copilot/contracts";
import { afterEach, beforeAll, beforeEach, describe, expect, test } from "@rstest/core";
import { ready, server } from "@serenity-kit/opaque";
import { resetTransport, setTransport } from "@web/api/client";
import { changePassword, enroll, login, register } from "@web/api/routes/password";
import { secretFor } from "@web/components/Encryption/ways";

const SERVER = "https://copilot.example";
const AT = "2026-11-26T10:00:00Z";
const FIRST = "correct horse battery";
const SECOND = "another long password";

const user = {
  id: "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100",
  username: "grace",
  displayName: "Grace",
  role: "user",
  disabled: false,
  pending: false,
  createdAt: AT,
  updatedAt: AT,
};

type Body = Record<string, string>;
type Sent = { path: string; body: Body; authorization: string | null };

let setup = "";
let record = "";
let state = "";
let sent: Sent[] = [];
/** Extra fields of the sign-in answer. */
let signIn: Body = {};
// RSAuth counts a started proof until it finishes. Its default lockout threshold is five.
const LOCKOUT_THRESHOLD = 5;
let unfinished = 0;

const answer = (data: unknown, status = 200) =>
  new Response(JSON.stringify({ data }), {
    status,
    headers: { "Content-Type": "application/json" },
  });

const registration = (registrationRequest: string) => ({
  registration: "registration-token",
  username: "grace",
  expiresAt: AT,
  ...server.createRegistrationResponse({
    serverSetup: setup,
    userIdentifier: "grace",
    registrationRequest,
  }),
});

function challenge(startLoginRequest: string): string {
  const started = server.startLogin({
    serverSetup: setup,
    registrationRecord: record,
    startLoginRequest,
    userIdentifier: "grace",
  });
  state = started.serverLoginState;
  return started.loginResponse;
}

/** Throws when the client did not prove the password, or not to this server. */
async function prove(finishLoginRequest: string, serverProof: string) {
  const { sessionKey } = server.finishLogin({ serverLoginState: state, finishLoginRequest });
  expect(serverProof).toBe(await bindToServer(SERVER, sessionKey));
}

const session = { token: "session", expiresAt: AT, user };

async function respond(path: string, body: Body): Promise<Response> {
  const text = (name: string) => body[name] ?? "";
  switch (path) {
    case "register/start":
    case "enroll/start":
    case "rekey/start":
      return answer(registration(text("registrationRequest")));
    case "register/finish":
      record = text("registrationRecord");
      return answer(session, 201);
    case "enroll/finish":
      record = text("registrationRecord");
      return answer({ passkeysEnded: 0 });
    case "rekey/finish":
      record = text("registrationRecord");
      return new Response(null, { status: 204 });
    case "login/start":
      if (unfinished >= LOCKOUT_THRESHOLD) return new Response(null, { status: 429 });
      unfinished++;
      return answer({
        login: "login-token",
        credentialResponse: challenge(text("credentialRequest")),
        expiresAt: AT,
      });
    case "login/finish":
      await prove(text("credentialFinalization"), text("serverProof"));
      unfinished = 0;
      if (signIn.status) {
        return answer({ ...signIn, challenge: "challenge", factors: ["totp"], expiresAt: AT }, 202);
      }
      return answer({ ...session, device: "device-token", ...signIn });
    case "/api/auth/logout":
      return new Response(null, { status: 204 });
    case "password/start":
      return answer({
        change: "change-token",
        credentialResponse: challenge(text("credentialRequest")),
        ...registration(text("registrationRequest")),
      });
    case "password/finish":
      await prove(text("credentialFinalization"), text("serverProof"));
      record = text("registrationRecord");
      return answer({ passkeysEnded: 0 });
    default:
      return new Response(null, { status: 404 });
  }
}

beforeAll(async () => {
  await ready;
  setup = server.createSetup();
});

function install(name: "localStorage" | "location", value: unknown): void {
  Object.defineProperty(globalThis, name, { configurable: true, value });
}

beforeEach(async () => {
  signIn = {};
  unfinished = 0;
  const stored = new Map<string, string>();
  install("localStorage", {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  });
  install("location", { href: `${SERVER}/sign-in` });
  setTransport({
    server: () => "",
    token: () => null,
    fetch: async (url, init) => {
      const path = url.replace("/api/auth/opaque/", "");
      const body = JSON.parse(String(init?.body ?? "{}")) as Body;
      sent.push({ path, body, authorization: new Headers(init?.headers).get("Authorization") });
      return respond(path, body);
    },
  });
  await register({ username: "grace", displayName: "Grace", password: FIRST, setupToken: "token" });
  sent = [];
});

afterEach(() => {
  for (const { body } of sent) {
    expect(JSON.stringify(body)).not.toContain(FIRST);
    expect(JSON.stringify(body)).not.toContain(SECOND);
  }
  sent = [];
  resetTransport();
  Reflect.deleteProperty(globalThis, "localStorage");
  Reflect.deleteProperty(globalThis, "location");
});

const change = (current: string) => changePassword({ username: "grace", current, new: SECOND });
const paths = () => sent.map((call) => call.path);

describe("unlocking an encrypted account", () => {
  test("repeated proofs end only the temporary session", async () => {
    setTransport({ token: () => "app-session" });
    for (let count = 0; count <= LOCKOUT_THRESHOLD; count++) {
      const key = await secretFor("password", "grace", FIRST);
      expect(key.length).toBeGreaterThan(0);
      expect(paths().slice(-3)).toEqual(["login/start", "login/finish", "/api/auth/logout"]);
      expect(sent.at(-3)?.authorization).toBe("Bearer app-session");
      expect(sent.at(-1)?.authorization).toBe("Bearer session");
      expect(unfinished).toBe(0);
    }
  }, 30_000);

  test("a second step creates no session to end", async () => {
    signIn = { status: "mfa_required" };
    const key = await secretFor("password", "grace", FIRST);
    expect(key.length).toBeGreaterThan(0);
    expect(paths()).toEqual(["login/start", "login/finish"]);
    expect(unfinished).toBe(0);
  });

  test("a wrong password still counts as a failed attempt", async () => {
    await expect(secretFor("password", "grace", SECOND)).rejects.toMatchObject({
      status: 400,
      code: "WRONG_PASSWORD",
    });
    expect(paths()).toEqual(["login/start"]);
    expect(unfinished).toBe(1);
  });
});

describe("password sign-in", () => {
  test("a registered password signs in", async () => {
    expect((await login({ username: "grace", password: FIRST })).token).toBe("session");
    expect(paths()).toEqual(["login/start", "login/finish"]);
  });

  test("a wrong password ends on the device", async () => {
    await expect(login({ username: "grace", password: SECOND })).rejects.toMatchObject({
      status: 401,
      code: "INVALID_CREDENTIALS",
    });
    expect(paths()).toEqual(["login/start"]);
  });

  test("a device that signed in says which one it is, for each username", async () => {
    await login({ username: "grace", password: FIRST });
    await login({ username: "Grace", password: FIRST });
    await login({ username: "ada", password: FIRST });
    await change(FIRST);
    const starts = sent.filter(({ path }) => path.endsWith("/start"));
    expect(starts.map(({ body }) => body.device)).toEqual([
      undefined,
      "device-token",
      undefined,
      "device-token",
    ]);
  });

  test("moves the password to a new server setup with the new session", async () => {
    signIn = { rekey: "grant" };
    await login({ username: "grace", password: FIRST });
    expect(paths()).toEqual(["login/start", "login/finish", "rekey/start", "rekey/finish"]);
    expect(sent[3]?.authorization).toBe("Bearer session");
    signIn = {};
    expect((await login({ username: "grace", password: FIRST })).token).toBe("session");
  });

  test("a password change needs the current one", async () => {
    await expect(change(SECOND)).rejects.toMatchObject({
      field: "current",
    });
    expect(paths()).toEqual(["password/start"]);
    await change(FIRST);
    expect((await login({ username: "grace", password: SECOND })).token).toBe("session");
  });

  test("an enrollment sets the password and signs in", async () => {
    expect((await enroll({ enrollment: "secret", password: SECOND })).token).toBe("session");
    expect(sent[0]?.body.enrollment).toBe("secret");
    expect(paths()).toEqual(["enroll/start", "enroll/finish", "login/start", "login/finish"]);
  });
});
