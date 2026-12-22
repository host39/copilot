// End-to-end encryption: which screen an account opens with, the ways to unlock, the settings,
// and an encrypted account's own AI connections. What the app does is tested in packages/device.

import type {
  AppEncryption,
  BackgroundModelsResponse,
  ConnectionResponse,
  ProviderResponse,
  UserResponse,
} from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { clearToken, setToken } from "@web/auth/token";
import ClosedView from "@web/components/Encryption/ClosedView";
import { EncryptionGate } from "@web/components/Encryption/EncryptionGate";
import { knowsKey } from "@web/components/Encryption/ways";
import { NoModels } from "@web/components/ModelPicker/NoModels";
import { encryptionQuery, isMoving, useManages } from "@web/hooks/useEncryption";
import path from "@web/routes/path";
import { type ConnectionForm, toRequest } from "@web/routes/settings/connection/form";
import ConnectionPage from "@web/routes/settings/connection/page";
import { toModels } from "@web/routes/settings/connections/background-models";
import ConnectionsPage from "@web/routes/settings/connections/page";
import EncryptionPage from "@web/routes/settings/encryption/page";
import { settingsSections } from "@web/routes/settings/layout";
import { SignInPanel } from "@web/routes/settings/tool-server/sign-in-panel";
import type { ReactNode } from "react";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const ada: UserResponse = {
  id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
  username: "ada",
  displayName: "Ada",
  role: "user",
  disabled: false,
  pending: false,
  createdAt: "2026-11-26T10:00:00Z",
  updatedAt: "2026-11-26T10:00:00Z",
};

const off: AppEncryption = {
  state: "off",
  elsewhere: false,
  problem: null,
  unsent: 0,
  remembered: true,
  ways: [],
};

const on: AppEncryption = {
  ...off,
  state: "on",
  ways: [
    { id: "1", kind: "recovery_key", label: "Recovery key", stale: false },
    { id: "2", kind: "password", label: "Password", stale: true },
    { id: "3", kind: "passphrase", label: "Passphrase", stale: false },
  ],
};

const provider: ProviderResponse = {
  id: "0195d6a4-1b2c-7d3e-8f40-000000000001",
  key: "0195d6a4-1b2c-7d3e-8f40-000000000002",
  name: "Home Server",
  kind: "openai",
  preset: "custom",
  api: "responses",
  baseUrl: "http://192.168.1.20:8080/v1",
  hasApiKey: true,
  headerNames: ["X-Team"],
  tags: [],
  audience: "everyone",
  status: { checkedAt: "2026-12-22T10:00:00Z", error: "The provider rejected its API key." },
  models: [],
};
const connection: ConnectionResponse = { provider, models: ["small", "large"] };

function native(): void {
  Object.defineProperty(globalThis, "isTauri", { value: true, configurable: true });
}

type Seed = {
  encryption?: AppEncryption;
  connections?: ConnectionResponse[];
  models?: BackgroundModelsResponse;
  role?: UserResponse["role"];
  url?: string;
};

function render(
  page: ReactNode,
  { encryption, connections, models, role = "user", url = "/" }: Seed
): string {
  const client = new QueryClient();
  setToken("token");
  client.setQueryData(["auth", "me", "token"], { ...ada, role });
  if (encryption) client.setQueryData(keys.encryption, encryption);
  if (connections) client.setQueryData(keys.connections, connections);
  if (models) client.setQueryData(keys.backgroundModels, models);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path={path.connection} element={page} />
          <Route path="*" element={page} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

const gate = (encryption?: AppEncryption) =>
  render(<EncryptionGate>the chats</EncryptionGate>, { encryption });

/** What an account shows that the gate keeps closed. */
function closed(encryption: AppEncryption): string {
  expect(gate(encryption)).not.toContain("the chats");
  return render(<ClosedView encryption={encryption} />, { encryption });
}

afterEach(() => {
  clearToken();
  Reflect.deleteProperty(globalThis, "isTauri");
});

describe("the gate", () => {
  test("opens an account that is not encrypted, or unlocked here", () => {
    expect(gate(off)).toContain("the chats");
    native();
    expect(gate(on)).toContain("the chats");
    expect(gate()).not.toContain("the chats");
  });

  test("sends an encrypted account on the web to the apps", () => {
    const html = closed({ ...off, state: "locked" });
    expect(html).toContain("https://github.com/host39/copilot/releases");
    expect(html).not.toContain("<form");
  });

  test("asks for one of the ways that still work", () => {
    native();
    const html = closed({ ...on, state: "locked" });
    expect(html).toContain("Unlock Your Account");
    expect(html).toContain('value="recovery_key"');
    expect(html).toContain('value="passphrase"');
    expect(html).not.toContain('value="password"');
    // Offline, or before the server said which ways there are.
    expect(closed({ ...off, state: "locked" })).toContain("Recovery Key");
  });

  test("shows what a device is doing, and lets another one take over", () => {
    native();
    const here = closed({ ...on, state: "turning_on", unsent: 1200, problem: "No connection." });
    expect(here).toContain("1,200 left to send");
    expect(here).toContain("No connection.");
    expect(here).toContain("Cancel");
    expect(here).not.toContain("Go On From Here");
    const there = closed({ ...on, state: "turning_off", elsewhere: true });
    expect(there).toContain("Go On From Here");
    expect(there).toContain("Stay Encrypted");
    expect(closed({ ...on, state: "loading" })).toContain("Loading Your Account");
  });

  test("does not believe a server that says encryption is off without proof", () => {
    native();
    const html = closed({ ...off, state: "unproven" });
    expect(html).toContain("I Turned It Off");
  });

  test("looks again soon while something moves", () => {
    expect(isMoving({ ...on, state: "loading" })).toBe(true);
    expect(isMoving({ ...on, unsent: 3 })).toBe(false);
    expect(encryptionQuery.queryKey).toEqual(keys.encryption);
  });
});

describe("settings", () => {
  test("the web explains encryption and leads to the apps, which turn it on", () => {
    const web = render(<EncryptionPage />, { encryption: off });
    expect(web).toContain("Copilot for Linux or Android");
    expect(web).not.toContain('<button type="button">Turn On Encryption');
    native();
    const app = render(<EncryptionPage />, { encryption: off });
    expect(app).toContain("Turn On Encryption");
    expect(app).toContain("Nobody can bring it");
  });

  test("an encrypted account manages its ways to unlock", () => {
    native();
    const html = render(<EncryptionPage />, { encryption: { ...on, remembered: false } });
    expect(html).toContain("no secret store");
    expect(html).toContain("Out of Date");
    expect(html).toContain("Renew Password");
    expect(html).toContain("Change Passphrase");
    // Without a recovery key there may be no way left, so it is only ever replaced.
    expect(html).toContain("Make New One");
  });

  test("a recovery key counts once its end was written down", () => {
    const key = "ABCD-EFGH-JK23";
    expect(knowsKey(key, "jk23")).toBe(true);
    expect(knowsKey(key, "H-JK23")).toBe(true);
    expect(knowsKey(key, "K23")).toBe(false);
    expect(knowsKey(key, "ABCD")).toBe(false);
  });

  test("only an encrypted account has AI connections of its own", () => {
    const labels = (encrypted: boolean) =>
      settingsSections(false, { memory: false, plugins: false }, encrypted).map(
        (section) => section.label
      );
    expect(labels(false)).toContain("Encryption");
    expect(labels(false)).not.toContain("AI Connections");
    expect(labels(true)).toContain("AI Connections");
    expect(render(<NoModels />, { encryption: on })).toContain(`href="${path.connectionNew}"`);
  });
});

function Manages() {
  return useManages() ? "manages" : "uses";
}

describe("tool servers", () => {
  const panel = (encryption: AppEncryption) =>
    render(
      <SignInPanel
        id="1"
        state="needs_sign_in"
        mark=""
        poll={{ queryKey: ["server"], queryFn: async () => null }}
        start={() => Promise.reject(new Error("not here"))}
        confirm={() => Promise.reject(new Error("not here"))}
        signOut={() => Promise.reject(new Error("not here"))}
        store={() => {}}
        intro="Signs in."
      />,
      { encryption, url: "/?code" }
    );

  test("the browser brings an encrypted account no code to type", () => {
    native();
    expect(panel(off)).toContain("Code From the Browser");
    const html = panel(on);
    expect(html).toContain("Sign In");
    expect(html).not.toContain("Code From the Browser");
  });

  test("nothing is shared with an encrypted account", () => {
    expect(render(<Manages />, { encryption: off, role: "administrator" })).toBe("manages");
    expect(render(<Manages />, { encryption: on, role: "administrator" })).toBe("uses");
    expect(render(<Manages />, { encryption: off })).toBe("uses");
  });
});

describe("AI connections", () => {
  const form: ConnectionForm = {
    name: " Mine ",
    preset: "openai",
    kind: "openai",
    api: "responses",
    baseUrl: "https://ignored.example",
    apiKey: " sk-1 ",
    withoutKey: false,
    rows: [],
    models: "",
  };

  test("a known provider needs only a key", () => {
    expect(toRequest(form)).toEqual({
      name: "Mine",
      preset: "openai",
      apiKey: "sk-1",
      headers: {},
      models: [],
    });
  });

  test("another server says what it speaks and where it is", () => {
    const own = { ...form, preset: "custom" as const, models: " small \n\nlarge\nsmall" };
    expect(toRequest(own)).toMatchObject({
      kind: "openai",
      api: "responses",
      baseUrl: "https://ignored.example",
      models: ["small", "large"],
    });
    expect(toRequest({ ...own, kind: "anthropic" })).not.toHaveProperty("api");
  });

  test("a change keeps the secrets left empty and forgets the key only when asked", () => {
    const rows = [
      { id: 1, name: "X-Team", value: "" },
      { id: 2, name: "X-New", value: "" },
    ];
    const kept = toRequest({ ...form, apiKey: "", rows }, connection);
    expect(kept).not.toHaveProperty("apiKey");
    expect(kept.headers).toEqual({ "X-Team": null, "X-New": "" });
    expect(toRequest({ ...form, apiKey: "", withoutKey: true }, connection).apiKey).toBeNull();
  });

  test("the list shows what does not work, and the form what is stored", () => {
    const list = render(<ConnectionsPage />, { connections: [connection] });
    expect(list).toContain("Home Server");
    expect(list).toContain("Not Working");
    const url = `/settings/connections/${provider.key}`;
    const page = render(<ConnectionPage />, { connections: [connection], url });
    expect(page).toContain('value="http://192.168.1.20:8080/v1"');
    expect(page).toContain('value="X-Team"');
    expect(page).toContain("Leave it empty to keep the stored key.");
    expect(page).toContain("small\nlarge");
  });
});

describe("the models for documents", () => {
  const { key: connectionId } = provider;
  const search = { connectionId, model: "words", queryPrefix: "query: ", documentPrefix: "" };

  const page = (models: BackgroundModelsResponse) =>
    render(<ConnectionsPage />, { connections: [connection], models });

  test("are off at first, and then say how far this device is", () => {
    const none = { models: { search: null, scans: null }, files: 0, error: null };
    expect(page(none)).toContain("Scanned Pages");
    expect(page(none)).not.toContain('name="searchModel"');
    const some = page({ ...none, models: { search, scans: null }, files: 2, error: "No answer." });
    expect(some).toContain('value="words"');
    expect(some).toContain("2 files left to prepare on this device.");
    expect(some).toContain("No answer.");
  });

  test("a prefix keeps its space, and no connection means off", () => {
    const form = new FormData();
    form.set("searchConnection", connectionId);
    form.set("searchModel", " words ");
    form.set("queryPrefix", "query: ");
    form.set("scansConnection", "");
    expect(toModels(form)).toEqual({ search, scans: null });
  });
});
