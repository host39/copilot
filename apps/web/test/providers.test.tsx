// The AI connections of the providers file as administrators see them: the list, one connection's
// page, and what regular users and an instance without models see instead.

import type { ProviderResponse, UserResponse } from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { clearToken, setToken } from "@web/auth/token";
import { NoModels } from "@web/components/ModelPicker/NoModels";
import path from "@web/routes/path";
import ProviderPage, { facts } from "@web/routes/settings/provider/page";
import { presetLabel } from "@web/routes/settings/providers/labels";
import ProvidersPage from "@web/routes/settings/providers/page";
import type { ReactElement } from "react";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

const ID = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100";
const AT = "2026-11-26T10:00:00Z";

const provider: ProviderResponse = {
  id: ID,
  key: "gateway",
  name: "Gateway",
  kind: "openai",
  preset: "custom",
  api: "chat_completions",
  baseUrl: "https://llm.example.com/v1",
  hasApiKey: true,
  headerNames: ["CF-Access-Client-Id"],
  tags: ["team:a"],
  audience: "everyone",
  status: { checkedAt: AT, error: null },
  models: [
    { id: "m1", remoteId: "fast-1", displayName: "Fast", available: true },
    { id: "m2", remoteId: "old-1", displayName: "Old", available: false },
  ],
};

function render(
  url: string,
  element: ReactElement,
  list: ProviderResponse[],
  role: UserResponse["role"] = "administrator"
): string {
  const client = new QueryClient();
  setToken("token");
  client.setQueryData(["auth", "me", "token"], {
    id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
    username: "ada",
    displayName: "Ada",
    role,
    disabled: false,
    pending: false,
    createdAt: AT,
    updatedAt: AT,
  } satisfies UserResponse);
  client.setQueryData(keys.providers, list);
  return renderToString(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path={path.provider} element={element} />
          <Route path="*" element={element} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

afterEach(clearToken);

test("presets have names; custom is an own server of its kind", () => {
  expect(presetLabel("openai", "openrouter")).toBe("OpenRouter");
  expect(presetLabel("anthropic", "anthropic")).toBe("Anthropic");
  expect(presetLabel("anthropic", "custom")).toBe("Anthropic (own server)");
});

describe("the list", () => {
  test("shows each connection's type, models, audience, and trouble, and nothing to add", () => {
    const failing: ProviderResponse = {
      ...provider,
      id: "p2",
      name: "Second",
      audience: "selected",
      status: { checkedAt: AT, error: "The provider rejected its API key." },
    };
    const html = render(path.providers, <ProvidersPage />, [provider, failing]);
    expect(html).toContain("OpenAI (own server) · 2 models");
    expect(html).toContain(`href="/settings/providers/${ID}"`);
    expect(html).toContain(">Everyone<");
    expect(html).toContain(">Selected users<");
    expect(html.match(/>Not working</g)).toHaveLength(1);
    expect(html).not.toContain("Add Provider");
  });

  test("without connections it names the providers file", () => {
    expect(render(path.providers, <ProvidersPage />, [])).toContain("PROVIDERS_FILE");
  });
});

describe("one connection", () => {
  test("lists what the file sets, leaving out what it does not", () => {
    expect(facts({ ...provider, headerNames: [], tags: [], status: null })).toEqual([
      { label: "Id", value: "gateway" },
      { label: "Type", value: "OpenAI (own server)" },
      { label: "Address", value: "https://llm.example.com/v1" },
      { label: "API key", value: "Set" },
      { label: "Last checked", value: "Not yet" },
    ]);
  });

  test("shows its models, marks the ones no longer offered, and offers no edit", () => {
    const html = render(`/settings/providers/${ID}`, <ProviderPage />, [provider]);
    expect(html).toContain("Gateway");
    expect(html).toContain("CF-Access-Client-Id");
    expect(html).toContain("fast-1");
    expect(html.match(/No longer offered/g)).toHaveLength(1);
    expect(html).not.toContain("<input");
  });

  test("shows why its last check failed", () => {
    const status = { checkedAt: AT, error: "The provider rejected its API key." };
    const html = render(`/settings/providers/${ID}`, <ProviderPage />, [{ ...provider, status }]);
    expect(html).toContain('role="alert"');
    expect(html).toContain("The provider rejected its API key.");
  });

  test("an unknown id says so", () => {
    expect(render("/settings/providers/other", <ProviderPage />, [provider])).toContain(
      "no such connection"
    );
  });
});

test("without models, administrators get a link and others a person to ask", () => {
  expect(render("/", <NoModels />, [])).toContain(`href="${path.providers}"`);
  const user = render("/", <NoModels />, [], "user");
  expect(user).toContain("Ask your administrator");
  expect(user).not.toContain("href");
});
