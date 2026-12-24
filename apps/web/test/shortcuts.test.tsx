// The keyboard shortcuts and the dialogs the address opens: the registry (no two shortcuts on one
// key press, no browser key taken, text input kept), the keys each platform shows, the cheat
// sheet, which addresses are dialogs and how they close, and Settings' list of sections.

import type { UserResponse } from "@copilot/contracts";
import { afterEach, describe, expect, test } from "@rstest/core";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { clearToken, setToken } from "@web/auth/token";
import { RouteDialog } from "@web/components/Dialog/RouteDialog";
import { AppShell } from "@web/components/Layout/AppShell";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { ariaKeys } from "@web/components/Shortcuts/Keys";
import { ShortcutsDialog } from "@web/components/Shortcuts/ShortcutsDialog";
import {
  closeStep,
  dialogAt,
  emptyTrail,
  follow,
  keepTrail,
  restoreTrail,
  type Trail,
} from "@web/routes/dialogs";
import path from "@web/routes/path";
import SettingsLayout, { currentSection, settingsSections } from "@web/routes/settings/layout";
import {
  comboKeys,
  comboText,
  findShortcut,
  firesWhile,
  focusState,
  GROUPS,
  hintFor,
  isMac,
  type KeyPress,
  matches,
  overlaps,
  SHORTCUTS,
  scopeOpen,
  stepChat,
  typingRule,
  withHint,
} from "@web/shortcuts";
import { renderToString } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";

afterEach(() => clearToken());

/** A key press with nothing held unless `extra` says so. */
function press(key: string, extra: Partial<KeyPress> = {}): KeyPress {
  return {
    key,
    code: "",
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    altKey: false,
    isComposing: false,
    defaultPrevented: false,
    ...extra,
  };
}

/** The shortcut a press names on Linux or Windows, focus nowhere to type. */
const linux = (event: KeyPress, focus: "none" | "empty" | "text" = "none") =>
  findShortcut(event, false, focus)?.id ?? null;

describe("the shortcut registry", () => {
  test("ids are unique and no two shortcuts can be the same key press", () => {
    const ids = SHORTCUTS.map((item) => item.id);
    expect(new Set(ids).size).toBe(ids.length);
    const combos = SHORTCUTS.flatMap((item) =>
      item.combos.map((combo) => ({ id: item.id, combo }))
    );
    for (const [index, left] of combos.entries()) {
      for (const right of combos.slice(index + 1)) {
        expect([left.id, right.id, overlaps(left.combo, right.combo)]).toEqual([
          left.id,
          right.id,
          false,
        ]);
      }
    }
  });

  test("leaves the browser's own keys alone", () => {
    // New window and tab, close, reload, the address bar, print, and tab switching.
    for (const key of ["n", "t", "w", "r", "l", "p", "Tab"]) {
      for (const shift of [false, true]) {
        expect(SHORTCUTS.flatMap((item) => item.combos)).not.toContainEqual(
          expect.objectContaining({ key, mod: true, shift })
        );
        expect(linux(press(key, { ctrlKey: true, shiftKey: shift }))).toBeNull();
      }
    }
    // Cmd+Shift+[ and ] switch tabs on a Mac.
    expect(findShortcut(press("[", { metaKey: true, shiftKey: true }), true, "none")).toBeNull();
    expect(findShortcut(press("]", { metaKey: true, shiftKey: true }), true, "none")).toBeNull();
    // The developer tools: F12, Ctrl+Shift+I and J, and Cmd+Option+I on a Mac.
    expect(linux(press("F12"))).toBeNull();
    expect(linux(press("I", { ctrlKey: true, shiftKey: true, code: "KeyI" }))).toBeNull();
    expect(linux(press("J", { ctrlKey: true, shiftKey: true, code: "KeyJ" }))).toBeNull();
    expect(
      findShortcut(press("ˆ", { metaKey: true, altKey: true, code: "KeyI" }), true, "none")
    ).toBeNull();
  });

  test("every shortcut has a group the cheat sheet shows and at least one combination", () => {
    for (const item of SHORTCUTS) {
      expect(GROUPS).toContain(item.group);
      expect(item.combos.length).toBeGreaterThan(0);
      expect(item.label.trim()).not.toBe("");
    }
  });

  test("Ctrl on Linux and Windows, Cmd on a Mac, never the other one", () => {
    expect(linux(press("k", { ctrlKey: true }))).toBe("search");
    expect(linux(press("k", { metaKey: true }))).toBeNull();
    expect(findShortcut(press("k", { metaKey: true }), true, "none")?.id).toBe("search");
    // Ctrl+K deletes to the line's end in a Mac's text fields.
    expect(findShortcut(press("k", { ctrlKey: true }), true, "text")).toBeNull();
    expect(findShortcut(press("k", { ctrlKey: true, metaKey: true }), true, "none")).toBeNull();
    expect(isMac("MacIntel")).toBe(true);
    expect(isMac("iPhone")).toBe(true);
    expect(isMac("Linux x86_64")).toBe(false);
    expect(isMac("Win32")).toBe(false);
  });

  test("the spec's combinations name their shortcuts", () => {
    expect(linux(press("O", { ctrlKey: true, shiftKey: true }))).toBe("newChat");
    expect(linux(press(",", { ctrlKey: true }))).toBe("settings");
    expect(linux(press("b", { ctrlKey: true }))).toBe("sidebar");
    expect(linux(press("M", { ctrlKey: true, shiftKey: true }))).toBe("model");
    expect(linux(press("C", { ctrlKey: true, shiftKey: true }))).toBe("copy");
    expect(linux(press("Backspace", { ctrlKey: true, shiftKey: true }))).toBe("delete");
    expect(linux(press("i", { ctrlKey: true }))).toBe("details");
    expect(linux(press("i", { ctrlKey: true }), "text")).toBe("details");
    expect(findShortcut(press("i", { metaKey: true }), true, "none")?.id).toBe("details");
    expect(linux(press("ArrowUp", { altKey: true }))).toBe("previousChat");
    expect(linux(press("ArrowDown", { altKey: true }))).toBe("nextChat");
    expect(linux(press("Escape"))).toBe("stop");
    expect(linux(press("Escape", { shiftKey: true }))).toBe("focus");
    expect(linux(press("/"))).toBe("focus");
    expect(linux(press("?", { shiftKey: true }))).toBe("help");
    expect(linux(press("/", { ctrlKey: true }))).toBe("help");
    // Layouts that need Shift for `/` still count it.
    expect(linux(press("/", { ctrlKey: true, shiftKey: true }))).toBe("help");
    expect(linux(press("/", { shiftKey: true }))).toBe("focus");
    // Shift changes the letter shortcuts: Ctrl+O and Ctrl+Shift+K are not shortcuts.
    expect(linux(press("o", { ctrlKey: true }))).toBeNull();
    expect(linux(press("k", { ctrlKey: true, shiftKey: true }))).toBeNull();
    expect(linux(press("k", { ctrlKey: true, altKey: true }))).toBeNull();
  });

  test("a letter counts by its place on layouts without Latin letters, never twice", () => {
    expect(linux(press("л", { ctrlKey: true, code: "KeyK" }))).toBe("search");
    expect(linux(press("ø", { ctrlKey: true, shiftKey: true, code: "KeyO" }))).toBe("newChat");
    // On Dvorak the K key types t: Ctrl+T stays the browser's, the typed letter wins.
    expect(linux(press("t", { ctrlKey: true, code: "KeyK" }))).toBeNull();
    expect(
      matches({ key: "k", mod: true }, press("k", { ctrlKey: true, code: "KeyV" }), false)
    ).toBe(true);
  });

  test("single keys never fire while typing; Ctrl combinations do; Alt waits for an empty field", () => {
    expect(typingRule({ key: "/" })).toBe("never");
    expect(typingRule({ key: "?", anyShift: true })).toBe("never");
    expect(typingRule({ key: "k", mod: true })).toBe("always");
    expect(typingRule({ key: "Escape" })).toBe("always");
    expect(typingRule({ key: "ArrowUp", alt: true })).toBe("empty");
    expect(linux(press("/"), "text")).toBeNull();
    expect(linux(press("/"), "empty")).toBeNull();
    expect(linux(press("?", { shiftKey: true }), "empty")).toBeNull();
    expect(linux(press("k", { ctrlKey: true }), "text")).toBe("search");
    expect(linux(press("Escape", { shiftKey: true }), "text")).toBe("focus");
    expect(linux(press("ArrowUp", { altKey: true }), "text")).toBeNull();
    expect(linux(press("ArrowUp", { altKey: true }), "empty")).toBe("previousChat");
    expect(firesWhile({ key: "/" }, "none")).toBe(true);
  });

  test("input methods and keys something else took are left alone", () => {
    expect(linux(press("k", { ctrlKey: true, isComposing: true }))).toBeNull();
    expect(linux(press("Process"))).toBeNull();
    expect(linux(press("k", { ctrlKey: true, defaultPrevented: true }))).toBeNull();
    // Enter and Shift+Enter belong to the composer.
    expect(linux(press("Enter"))).toBeNull();
    expect(linux(press("Enter", { shiftKey: true }))).toBeNull();
  });

  test("tells text fields from other focus", () => {
    expect(focusState(null)).toBe("none");
    expect(focusState({ tagName: "BUTTON" })).toBe("none");
    expect(focusState({ tagName: "INPUT", type: "checkbox", value: "on" })).toBe("none");
    expect(focusState({ tagName: "INPUT", type: "text", value: "" })).toBe("empty");
    expect(focusState({ tagName: "INPUT", type: "search", value: "rust" })).toBe("text");
    expect(focusState({ tagName: "TEXTAREA", value: "" })).toBe("empty");
    expect(focusState({ tagName: "TEXTAREA", value: "hello" })).toBe("text");
    expect(focusState({ tagName: "SELECT", value: "" })).toBe("text");
    expect(focusState({ tagName: "DIV", isContentEditable: true, textContent: "" })).toBe("empty");
    expect(focusState({ tagName: "DIV", isContentEditable: true, textContent: "x" })).toBe("text");
  });

  test("app shortcuts work over the dialogs the address opens; page ones need nothing open", () => {
    expect(scopeOpen("app", [])).toBe(true);
    expect(scopeOpen("app", ["route"])).toBe(true);
    expect(scopeOpen("app", ["drawer"])).toBe(true);
    expect(scopeOpen("app", ["route", "other"])).toBe(false);
    expect(scopeOpen("page", [])).toBe(true);
    expect(scopeOpen("page", ["route"])).toBe(false);
    expect(scopeOpen("local", [])).toBe(false);
  });

  test("previous and next chat follow the sidebar's order and stop at its ends", () => {
    const ids = ["a", "b", "c"];
    expect(stepChat(ids, "b", 1)).toBe("c");
    expect(stepChat(ids, "b", -1)).toBe("a");
    expect(stepChat(ids, "c", 1)).toBeNull();
    expect(stepChat(ids, "a", -1)).toBeNull();
    expect(stepChat(ids, null, 1)).toBe("a");
    expect(stepChat(ids, "gone", -1)).toBe("a");
    expect(stepChat([], null, 1)).toBeNull();
  });
});

describe("shortcut keys on screen", () => {
  test("each platform's keys and order", () => {
    const newChat = { key: "o", mod: true, shift: true };
    expect(comboKeys(newChat, true)).toEqual(["⇧", "⌘", "O"]);
    expect(comboKeys(newChat, false)).toEqual(["Ctrl", "Shift", "O"]);
    expect(comboText(newChat, true)).toBe("⇧⌘O");
    expect(comboText(newChat, false)).toBe("Ctrl+Shift+O");
    expect(comboText({ key: "ArrowUp", alt: true }, true)).toBe("⌥↑");
    expect(comboText({ key: "Backspace", mod: true, shift: true }, false)).toBe(
      "Ctrl+Shift+Backspace"
    );
    expect(comboText({ key: "Backspace", mod: true, shift: true }, true)).toBe("⇧⌘⌫");
    expect(comboText({ key: "?", anyShift: true }, false)).toBe("?");
    expect(hintFor("search", false)).toBe("Ctrl+K");
    expect(hintFor("search", true)).toBe("⌘K");
    expect(withHint("Search", "search", false)).toBe("Search (Ctrl+K)");
  });

  test("screen readers hear the shortcuts as aria-keyshortcuts", () => {
    expect(ariaKeys("search", false)).toBe("Control+K");
    expect(ariaKeys("search", true)).toBe("Meta+K");
    expect(ariaKeys("help", false)).toBe("? Control+/");
    expect(ariaKeys("newChat", false)).toBe("Control+Shift+O");
  });

  test("the cheat sheet lists every shortcut by group with the platform's keys", () => {
    const html = renderToString(<ShortcutsDialog open onClose={() => undefined} mac={false} />);
    expect(html).toContain("Keyboard Shortcuts");
    for (const group of GROUPS) expect(html).toContain(`>${group}</h2>`);
    for (const item of SHORTCUTS) expect(html).toContain(item.label);
    expect(html).toContain('<kbd class="kbd">Ctrl</kbd>');
    expect(html.indexOf(">General<")).toBeLessThan(html.indexOf(">Navigation<"));
    expect(html.indexOf(">Navigation<")).toBeLessThan(html.indexOf(">Chat<"));
    const mac = renderToString(<ShortcutsDialog open onClose={() => undefined} mac />);
    expect(mac).toContain('<kbd class="kbd">⌘</kbd>');
    expect(mac).not.toContain(">Ctrl<");
  });
});

describe("dialogs with their own addresses", () => {
  test("names the addresses that open as dialogs", () => {
    expect(dialogAt("/search")).toBe("search");
    expect(dialogAt("/search/")).toBe("search");
    expect(dialogAt("/projects/new")).toBe("project");
    expect(dialogAt("/settings")).toBe("settings");
    expect(dialogAt("/settings/providers/abc")).toBe("settings");
    expect(dialogAt("/settings/tools/abc")).toBe("settings");
    expect(dialogAt("/scheduled")).toBe("scheduled");
    expect(dialogAt("/scheduled/abc")).toBe("scheduled");
    expect(dialogAt("/")).toBeNull();
    expect(dialogAt("/projects")).toBeNull();
    expect(dialogAt("/projects/abc")).toBeNull();
    expect(dialogAt("/chats/abc")).toBeNull();
    expect(dialogAt("/settingsx")).toBeNull();
  });

  /** Moves through `stops` ([place, history index]) and returns the trail. */
  function walk(stops: [string, number][]): Trail<string> {
    return stops.reduce(
      (trail, [place, index]) => follow(trail, { place, index, dialog: dialogAt(place) !== null }),
      emptyTrail<string>()
    );
  }

  test("a link opens a dialog over the page; closing goes back past its entries", () => {
    const trail = walk([
      ["/chats/a", 3],
      ["/settings", 4],
      ["/settings/providers", 5],
      ["/settings/providers/p", 6],
    ]);
    expect(trail.page).toBe("/chats/a");
    expect(closeStep(trail, 6)).toEqual({ go: -3 });
    // Back inside the dialog keeps it on the same page.
    const back = follow(trail, { place: "/settings/providers", index: 5, dialog: true });
    expect(back.page).toBe("/chats/a");
    expect(closeStep(back, 5)).toEqual({ go: -2 });
  });

  test("forward into a dialog opens it over the page before it again", () => {
    const trail = walk([
      ["/chats/a", 3],
      ["/search", 4],
      ["/chats/a", 3],
      ["/search", 4],
    ]);
    expect(trail.page).toBe("/chats/a");
    expect(closeStep(trail, 4)).toEqual({ go: -1 });
  });

  test("moving from one dialog to another keeps the page and the first entry", () => {
    const trail = walk([
      ["/", 0],
      ["/search", 1],
      ["/settings", 2],
    ]);
    expect(trail.page).toBe("/");
    expect(closeStep(trail, 2)).toEqual({ go: -2 });
  });

  test("opened by its address (a reload, a pasted link), it closes in place", () => {
    const trail = walk([["/settings/providers", 0]]);
    expect(trail.page).toBeNull();
    expect(closeStep(trail, 0)).toEqual({ replace: true });
    // Reached by back from a later page, the entry before it is unknown.
    const backward = walk([
      ["/chats/a", 5],
      ["/search", 4],
    ]);
    expect(backward.page).toBe("/chats/a");
    expect(closeStep(backward, 4)).toEqual({ replace: true });
  });

  test("a reload over a dialog finds the page behind it and the way back", () => {
    const place = (pathname: string) => ({ pathname, search: "", hash: "" });
    const trail = [
      [place("/chats/a"), 3],
      [place("/settings"), 4],
      [place("/settings/providers"), 5],
    ].reduce(
      (current, [at, index]) =>
        follow(current, {
          place: at as ReturnType<typeof place>,
          index: index as number,
          dialog: dialogAt((at as ReturnType<typeof place>).pathname) !== null,
        }),
      emptyTrail<ReturnType<typeof place>>()
    );
    const kept = keepTrail(trail);
    expect(kept).not.toBeNull();
    const restored = restoreTrail(kept, 5, (page) => ({ ...page, key: "restored" }));
    expect(restored?.page).toEqual({ pathname: "/chats/a", search: "", hash: "", key: "restored" });
    // The reloaded entry follows the restored trail and goes back past the dialog's entries.
    const again = follow(restored ?? emptyTrail(), {
      place: { ...place("/settings/providers"), key: "now" },
      index: 5,
      dialog: true,
    });
    expect(closeStep(again, 5)).toEqual({ go: -2 });
    // Kept for another entry, or nothing kept: the page behind is unknown.
    expect(restoreTrail(kept, 7, (page) => page)).toBeNull();
    expect(restoreTrail(null, 5, (page) => page)).toBeNull();
    expect(restoreTrail("not json", 5, (page) => page)).toBeNull();
    // A page keeps nothing.
    expect(keepTrail(follow(trail, { place: place("/"), index: 6, dialog: false }))).toBeNull();
  });

  const user: UserResponse = {
    id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
    username: "ada",
    displayName: "Ada",
    role: "administrator",
    disabled: false,
    pending: false,
    createdAt: "2026-11-26T10:00:00Z",
    updatedAt: "2026-11-26T10:00:00Z",
  };

  function shell(url: string) {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], user);
    const pages = (
      <Route
        path={path.home}
        element={
          <>
            <PageTitle page="Behind" />
            <p>Home screen</p>
          </>
        }
      />
    );
    const dialogs = (
      <>
        <Route element={<RouteDialog title="Settings" placement="wide" />}>
          <Route path={`${path.settings}/*`} element={<p>Settings screen</p>} />
        </Route>
        <Route path="*" element={null} />
      </>
    );
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[url]}>
          <Routes>
            <Route path="*" element={<AppShell pages={pages} dialogs={dialogs} />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  test("a dialog's address shows the dialog over the new chat screen, which leaves the tab title", () => {
    const html = shell("/settings/providers");
    expect(html).toContain("Home screen");
    expect(html).toContain("Settings screen");
    expect(html).toMatch(/<dialog[^>]*data-route=""/);
    expect(html).not.toContain("Copilot | Behind");
    const page = shell("/");
    expect(page).toContain("Home screen");
    expect(page).toContain("Copilot | Behind");
    expect(page).not.toContain("Settings screen");
    expect(page).not.toContain("data-route");
  });
});

describe("Settings' sections", () => {
  const NO_FEATURES = { memory: false, plugins: false };

  test("Memory and Plugins show while the server has them on", () => {
    const labels = settingsSections(false, { memory: true, plugins: true }).map(
      (item) => item.label
    );
    expect(labels).toContain("Memory");
    expect(labels).toContain("Plugins");
  });

  test("Providers and Users are for administrators; the address picks the section", () => {
    expect(settingsSections(false, NO_FEATURES).map((item) => item.label)).toEqual([
      "Account",
      "Appearance",
      "Home",
      "Personal Instructions",
      "Notes",
      "Features",
      "Usage",
      "Review",
      "Retention",
      "Tool Servers",
      "Devices",
      "Encryption",
    ]);
    const sections = settingsSections(true, NO_FEATURES);
    expect(sections.map((item) => item.label)).toContain("Users");
    expect(currentSection(sections, "/settings")).toBe(path.account);
    expect(currentSection(sections, "/settings/")).toBe(path.account);
    expect(currentSection(sections, "/settings/providers/abc")).toBe(path.providers);
    expect(currentSection(sections, "/settings/tools/new")).toBe(path.toolServers);
    expect(currentSection(sections, "/settings/users/abc")).toBe(path.users);
    expect(currentSection(settingsSections(false, NO_FEATURES), "/settings/users")).toBeNull();
    expect(currentSection(sections, "/settings/nothing")).toBeNull();
  });

  function layout(url: string, role: UserResponse["role"] = "administrator") {
    const client = new QueryClient();
    setToken("token");
    client.setQueryData(["auth", "me", "token"], {
      id: "0195d6a4-1b2c-7d3e-8f40-123456789abc",
      username: "ada",
      displayName: "Ada",
      role,
      disabled: false,
      pending: false,
      createdAt: "2026-11-26T10:00:00Z",
      updatedAt: "2026-11-26T10:00:00Z",
    } satisfies UserResponse);
    return renderToString(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[url]}>
          <Routes>
            <Route path={path.settings} element={<SettingsLayout />}>
              <Route index element={<p>Account section</p>} />
              <Route path="*" element={<p>Some section</p>} />
            </Route>
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    );
  }

  test("phones show the list alone at Settings and a section alone at its address", () => {
    const list = layout("/settings");
    expect(list).toMatch(/<nav aria-label="Settings" class="flex /);
    expect(list).toMatch(/<div class="hidden [^"]*md:flex">.*Account section/);
    // Wide windows show Account there, marked in the list.
    expect(list).toMatch(/aria-current="page" class="[^"]*" href="\/settings\/account"/);

    const section = layout("/settings/providers/abc");
    expect(section).toMatch(/<nav aria-label="Settings" class="hidden [^"]*md:flex/);
    expect(section).toMatch(/aria-current="page" class="[^"]*" href="\/settings\/providers"/);
    expect(section).not.toMatch(/aria-current="page" class="[^"]*" href="\/settings\/account"/);
    expect(section).toContain("Some section");
  });

  test("lists Users for administrators only", () => {
    expect(layout("/settings")).toContain('href="/settings/users"');
    expect(layout("/settings", "user")).not.toContain('href="/settings/users"');
  });
});
