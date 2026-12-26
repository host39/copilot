// Platform behavior and the tools menu: the Android back button, the chat list beneath a deep link on phones, closing the topmost dialog, and which tools
// a chat uses with what each change stores.

import type { PersonaResponse, ToolServerResponse } from "@copilot/contracts";
import { describe, expect, test } from "@rstest/core";
import { draftBody, retryBody } from "@web/components/Chat/StartChat";
import { ToolsMenu } from "@web/components/Chat/ToolsMenu";
import {
  builtinOn,
  serverRows,
  setBuiltin,
  setServer,
  TOOLS_OFF_NOTE,
  toolsWarning,
} from "@web/components/Chat/tools";
import { backAction, closeTop, NARROW_QUERY, needsHome } from "@web/components/Layout/platform";
import { renderToString } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";

const AT = "2026-11-26T10:00:00Z";
const PERSONA = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708200";
const MODEL = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708101";
const WEATHER = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708300";
const FILES = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708301";
const OFF = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708302";

describe("the Android back button", () => {
  test("closes an overlay first, then goes back, then to the chat list, then leaves", () => {
    expect(backAction({ overlay: true, canGoBack: true, atHome: false })).toBe("close");
    expect(backAction({ overlay: true, canGoBack: false, atHome: true })).toBe("close");
    expect(backAction({ overlay: false, canGoBack: true, atHome: false })).toBe("back");
    expect(backAction({ overlay: false, canGoBack: true, atHome: true })).toBe("back");
    expect(backAction({ overlay: false, canGoBack: false, atHome: false })).toBe("home");
    expect(backAction({ overlay: false, canGoBack: false, atHome: true })).toBe("exit");
  });

  test("a phone opened on a deep link gets the chat list beneath it", () => {
    expect(needsHome({ index: 0, atHome: false, narrow: true })).toBe(true);
    expect(needsHome({ index: 0, atHome: true, narrow: true })).toBe(false);
    expect(needsHome({ index: 3, atHome: false, narrow: true })).toBe(false);
    expect(needsHome({ index: 0, atHome: false, narrow: false })).toBe(false);
    expect(NARROW_QUERY).toBe("(max-width: 63.99rem)");
  });

  test("closes the topmost dialog the way Escape does", () => {
    const calls: string[] = [];
    const dialog = (name: string, keep = false, request = false) => ({
      close: () => calls.push(`${name}.close`),
      dispatchEvent: (event: Event) => {
        calls.push(`${name}.${event.type}`);
        return !keep;
      },
      ...(request ? { requestClose: () => calls.push(`${name}.requestClose`) } : {}),
    });
    expect(closeTop([])).toBe(false);
    expect(closeTop([dialog("drawer"), dialog("sheet")])).toBe(true);
    expect(calls).toEqual(["sheet.cancel", "sheet.close"]);

    calls.length = 0;
    // A dialog that keeps itself open (an action is running) stays open.
    expect(closeTop([dialog("busy", true)])).toBe(true);
    expect(calls).toEqual(["busy.cancel"]);

    calls.length = 0;
    expect(closeTop([dialog("modern", false, true)])).toBe(true);
    expect(calls).toEqual(["modern.requestClose"]);
  });
});

function server(id: string, name: string, extra: Partial<ToolServerResponse> = {}) {
  return {
    id,
    name,
    slug: name.toLowerCase(),
    transport: "http",
    url: `https://${name.toLowerCase()}.example/mcp`,
    stdio: null,
    device: null,
    approval: "ask",
    toolModes: {},
    enabled: true,
    credentials: "missing",
    authMode: "none",
    oauth: null,
    protocolVersion: null,
    tools: null,
    toolsFetchedAt: null,
    reviewRequired: false,
    reviewToken: "shown-list",
    shared: null,
    access: "owner",
    createdAt: AT,
    updatedAt: AT,
    ...extra,
  } satisfies ToolServerResponse;
}

const servers = [
  server(WEATHER, "Weather"),
  server(FILES, "Files", { reviewRequired: true }),
  server(OFF, "Retired", { enabled: false }),
];

const persona: Pick<PersonaResponse, "id" | "toolServerIds" | "builtinTools"> = {
  id: PERSONA,
  toolServerIds: [WEATHER],
  builtinTools: ["schedules"],
};

describe("the tools menu", () => {
  test("lists the servers turned on in Settings, the persona's checked and labeled", () => {
    expect(serverRows(servers, persona, [])).toEqual([
      { id: WEATHER, name: "Weather", on: true, fromPersona: true, review: false },
      { id: FILES, name: "Files", on: false, fromPersona: false, review: true },
    ]);
    expect(
      serverRows(servers, persona, [
        { serverId: WEATHER, enabled: false },
        { serverId: FILES, enabled: true },
      ]).map((row) => row.on)
    ).toEqual([false, true]);
    expect(serverRows(servers, null, []).every((row) => !row.on && !row.fromPersona)).toBe(true);
    expect(serverRows(undefined, persona, [])).toEqual([]);
  });

  test("a change stores an override only where the chat differs from its persona", () => {
    expect(setServer(persona, [], WEATHER, false)).toEqual([{ serverId: WEATHER, enabled: false }]);
    expect(setServer(persona, [{ serverId: WEATHER, enabled: false }], WEATHER, true)).toEqual([]);
    expect(setServer(persona, [], FILES, true)).toEqual([{ serverId: FILES, enabled: true }]);
    expect(setServer(persona, [{ serverId: FILES, enabled: true }], FILES, false)).toEqual([]);
    expect(setServer(null, [], WEATHER, true)).toEqual([{ serverId: WEATHER, enabled: true }]);
    expect(setServer(persona, [{ serverId: FILES, enabled: true }], WEATHER, false)).toEqual([
      { serverId: FILES, enabled: true },
      { serverId: WEATHER, enabled: false },
    ]);
  });

  test("built-in tools follow the persona until the chat chooses its own", () => {
    expect(builtinOn(null, persona)).toEqual(["schedules"]);
    expect(builtinOn([], persona)).toEqual([]);
    expect(builtinOn(null, null)).toEqual(["files"]);
    expect(setBuiltin([], "schedules", true)).toEqual(["schedules"]);
    expect(setBuiltin(["schedules"], "schedules", true)).toEqual(["schedules"]);
    expect(setBuiltin(["schedules"], "schedules", false)).toEqual([]);
  });

  test("the button warns when tools are on and the model cannot call them", () => {
    expect(toolsWarning(true, { tools: false })).toBe(true);
    expect(toolsWarning(true, { tools: true })).toBe(false);
    expect(toolsWarning(false, { tools: false })).toBe(false);
    expect(toolsWarning(true, undefined)).toBe(false);
    expect(TOOLS_OFF_NOTE).toContain("Tools are off for this model");
  });

  test("the button names the warning; the menu opens on demand", () => {
    const render = (warning: boolean) =>
      renderToString(
        <MemoryRouter>
          <ToolsMenu
            servers={servers}
            persona={persona}
            choice={{ toolOverrides: [], builtinTools: null }}
            onChange={() => undefined}
            warning={warning}
          />
        </MemoryRouter>
      );
    expect(render(false)).toContain('aria-label="Tools"');
    expect(render(false)).toContain('aria-expanded="false"');
    expect(render(true)).toContain('aria-label="Tools (the model cannot call them)"');
  });

  test("a new chat sends only the tools its draft changed", () => {
    const none = { toolOverrides: [], builtinTools: null };
    expect(draftBody(MODEL, persona, null, none)).toEqual({ modelId: MODEL, personaId: PERSONA });
    expect(
      draftBody(MODEL, persona, "low", {
        toolOverrides: [{ serverId: WEATHER, enabled: false }],
        builtinTools: [],
      })
    ).toEqual({
      modelId: MODEL,
      personaId: PERSONA,
      reasoning: "low",
      toolOverrides: [{ serverId: WEATHER, enabled: false }],
      builtinTools: [],
    });
  });

  test("sending again after a failed first send brings the created chat in line with the draft", () => {
    // Every choice is sent, so one changed back to its default also reaches the chat.
    const none = { toolOverrides: [], builtinTools: null };
    expect(retryBody(MODEL, null, none, false)).toEqual({
      modelId: MODEL,
      reasoning: null,
      toolOverrides: [],
      builtinTools: null,
      voiceReplies: false,
      tags: null,
    });
    expect(
      retryBody(MODEL, "high", { toolOverrides: [], builtinTools: ["schedules"] }, true, [])
    ).toEqual({
      modelId: MODEL,
      reasoning: "high",
      toolOverrides: [],
      builtinTools: ["schedules"],
      voiceReplies: true,
      tags: [],
    });
  });

  test("a new chat sends its own LiteLLM tags only when the draft chose them", () => {
    const none = { toolOverrides: [], builtinTools: null };
    expect(draftBody(MODEL, persona, null, none, false, null)).toEqual({
      modelId: MODEL,
      personaId: PERSONA,
    });
    expect(draftBody(MODEL, persona, null, none, false, [])).toEqual({
      modelId: MODEL,
      personaId: PERSONA,
      tags: [],
    });
    expect(draftBody(MODEL, persona, null, none, false, ["restricted"])).toEqual({
      modelId: MODEL,
      personaId: PERSONA,
      tags: ["restricted"],
    });
  });
});
