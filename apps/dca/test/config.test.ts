// The Linux app's configuration and the shell it shares with the Android app
// (packages/native): what it bundles, its Content-Security-Policy (the web app's policy with API
// traffic on IPC), the capability that scopes every plugin it ships, and its desktop links.

import { readFileSync } from "node:fs";
import { describe, expect, test } from "@rstest/core";

const read = (file: string) => readFileSync(file, "utf8");

type Permission = string | { identifier: string; allow?: { url: string }[] };

const config = JSON.parse(read("tauri.conf.json")) as {
  productName: string;
  version: string;
  identifier: string;
  build: Record<string, unknown>;
  app: {
    withGlobalTauri: boolean;
    windows: Record<string, unknown>[];
    security: Record<string, unknown> & { csp: string };
  };
  bundle: { icon: string[]; targets: string[]; linux: Record<string, unknown> };
  plugins: { "deep-link": Record<string, unknown> };
};

const capability = JSON.parse(read("capabilities/default.json")) as {
  windows: string[];
  permissions: Permission[];
};

const main = read("src/main.rs");
const manifest = read("Cargo.toml");
const shell = read("../../packages/native/src/lib.rs");

/** A policy as its directives, each with its sources in order. */
function directives(policy: string): Map<string, string[]> {
  const parsed = new Map<string, string[]>();
  for (const part of policy.split(";")) {
    const [name, ...sources] = part.trim().split(/\s+/);
    if (name) parsed.set(name, sources);
  }
  return parsed;
}

/** The policy the server sends with the web bundle (`CSP` in `packages/routes/src/routes/web.rs`). */
function webPolicy(): string {
  const source = read("../../packages/routes/src/routes/web.rs");
  const literal = /pub const CSP: &str = "((?:[^"\\]|\\\n|\\.)*)";/.exec(source)?.[1];
  if (literal === undefined) throw new Error("CSP not found in web.rs");
  return literal.replace(/\\\n\s*/g, "");
}

function identifiers(): string[] {
  return capability.permissions.map((entry) =>
    typeof entry === "string" ? entry : entry.identifier
  );
}

function scope(identifier: string): string[] {
  const entry = capability.permissions.find(
    (item) => (typeof item === "string" ? item : item.identifier) === identifier
  );
  return typeof entry === "object" ? (entry.allow ?? []).map((rule) => rule.url) : [];
}

/** The crate names in one dependency table of a Cargo manifest. */
function crates(table: string, source = manifest): string[] {
  const body = source.split(`${table}\n`)[1]?.split(/^\[/m)[0] ?? "";
  return [...body.matchAll(/^([a-z0-9_-]+)\s*=/gm)].map((match) => match[1]);
}

describe("app", () => {
  test("is Copilot under the identifier com.host39.copilot, versioned by package.json", () => {
    expect(config.productName).toBe("Copilot");
    expect(config.identifier).toBe("com.host39.copilot");
    expect(config.version).toBe("./package.json");
    expect(JSON.parse(read("package.json")).version).toMatch(/^\d+\.\d+\.\d+$/);
  });

  test("bundles the web app's production build and develops against its dev server", () => {
    expect(config.build).toMatchObject({
      beforeDevCommand: "pnpm --filter @copilot/web dev",
      devUrl: "http://localhost:4000",
      beforeBuildCommand: "pnpm --filter @copilot/web build",
      frontendDist: "../web/dist",
    });
  });

  test("keeps the default http scheme, so localStorage (the token) never moves", () => {
    for (const window of config.app.windows) expect(window.useHttpsScheme ?? false).toBe(false);
    expect(config.app.withGlobalTauri).toBe(false);
  });

  test("uses the icons the shell keeps for both apps", () => {
    for (const icon of config.bundle.icon)
      expect(icon).toMatch(/^\.\.\/\.\.\/packages\/native\/icons\//);
  });
});

describe("content security policy", () => {
  test("is the web app's policy, with API traffic allowed only over IPC", () => {
    const web = directives(webPolicy());
    const native = directives(config.app.security.csp);
    expect(native.get("connect-src")).toEqual(["ipc:", "http://ipc.localhost"]);
    web.delete("connect-src");
    native.delete("connect-src");
    expect([...native]).toEqual([...web]);
  });

  test("is not loosened elsewhere in the configuration", () => {
    expect(config.app.security.dangerousDisableAssetCspModification ?? false).toBe(false);
    expect(config.app.security.devCsp).toBeUndefined();
    expect(config.app.security.assetProtocol).toBeUndefined();
  });
});

describe("capability", () => {
  test("covers the main window with the minimal set of permissions", () => {
    expect(capability.windows).toEqual(["main"]);
    expect(identifiers().sort()).toEqual([
      "allow-api",
      "allow-cancel",
      "allow-save-file",
      "background:default",
      "core:app:allow-exit",
      "core:app:default",
      "core:event:allow-listen",
      "core:event:allow-unlisten",
      "deep-link:allow-get-current",
      "modules:default",
      "opener:allow-open-url",
      "programs:default",
    ]);
  });

  test("gives the web view no file system or dialog commands of its own", () => {
    // Downloads go through the shell's `save_file` command, which always asks with the save dialog.
    expect(identifiers().filter((id) => /^(fs|dialog):/.test(id))).toEqual([]);
    const commands =
      /AppManifest::new\(\)\.commands\(&\[([^\]]*)\]/.exec(read("build.rs"))?.[1] ?? "";
    expect(commands.match(/\w+/g)).toEqual(["api", "cancel", "save_file"]);
  });

  test("opens only web and mail links in other apps", () => {
    expect(scope("opener:allow-open-url")).toEqual(["http://*", "https://*", "mailto:*"]);
  });

  test("the page may read links and nothing more of the deep-link plugin", () => {
    expect(identifiers().filter((id) => id.startsWith("deep-link:"))).toEqual([
      "deep-link:allow-get-current",
    ]);
    expect(identifiers().filter((id) => id.startsWith("core:event:"))).toEqual([
      "core:event:allow-listen",
      "core:event:allow-unlisten",
    ]);
  });
});

describe("shell", () => {
  test("ships only the deep-link, opener, dialog, and file system plugins, and the navigation guard", () => {
    const shipped = crates("[dependencies]", read("../../packages/native/Cargo.toml"));
    expect(shipped.filter((name) => name.startsWith("tauri-plugin"))).toEqual([
      "tauri-plugin-deep-link",
      "tauri-plugin-dialog",
      "tauri-plugin-fs",
      "tauri-plugin-opener",
    ]);
    const plugins = [...shell.matchAll(/\.plugin\((\w+)::init\(\)\)/g)];
    expect(plugins.map((match) => match[1])).toEqual([
      "tauri_plugin_deep_link",
      "tauri_plugin_opener",
      "tauri_plugin_dialog",
      "tauri_plugin_fs",
      "navigation",
    ]);
    const handler = /generate_handler!\[([^\]]*)\]/.exec(shell)?.[1] ?? "";
    expect(handler.split(",").map((command) => command.trim())).toEqual([
      "api::api",
      "api::cancel",
      "files::save_file",
    ]);
  });

  test("the main web view stays on the bundle; other web links open in the system browser", () => {
    const navigation = read("../../packages/native/src/navigation.rs");
    // The rules themselves have Rust unit tests (`navigation.rs`).
    expect(navigation).toContain('"tauri" => url.host_str() == Some("localhost")');
    expect(navigation).toContain('"http" => url.host_str() == Some("tauri.localhost")');
    expect(navigation).toContain("webview.opener().open_url(url.as_str(), None::<&str>)");
    // The dev server is allowed only under `tauri dev`, never in a built app.
    expect(navigation).toContain("let dev = if tauri::is_dev() {");
  });

  test("every permission request of the web view goes to the microphone-only answer", () => {
    expect(shell).toContain(".on_permission_request(|_, kind| microphone::answer(kind))");
    // The answer itself has Rust unit tests: allow the microphone, deny every other kind.
    expect(read("../../packages/native/src/microphone.rs")).toMatch(
      /match kind \{\s*PermissionKind::Microphone => PermissionResponse::Allow,\s*_ => PermissionResponse::Deny,\s*\}/
    );
  });

  test("the app uses the shell and names every plugin its capability grants", () => {
    expect(main).toContain('copilot_native::configure(builder, "Copilot for Linux")');
    // Tauri's build script reads a plugin's permissions only from the app's own dependencies.
    expect(crates("[dependencies]")).toEqual(
      expect.arrayContaining(["tauri-plugin-deep-link", "tauri-plugin-opener"])
    );
  });
});

describe("deep links", () => {
  test("the app takes the copilot scheme", () => {
    expect(config.plugins["deep-link"]).toEqual({ desktop: { schemes: ["copilot"] } });
  });

  test("the web app builds and reads the links of that scheme, host, and path", () => {
    const appLink = read("../web/src/routes/settings/tool-server/app-link.ts");
    expect(appLink).toContain('export const APP_SCHEME = "copilot";');
    // biome-ignore lint/suspicious/noTemplateCurlyInString: the line is matched as source text.
    expect(appLink).toContain("const LINK_BASE = `${APP_SCHEME}://oauth/done`;");
  });

  test("default Linux bundles exclude AppImage", () => {
    expect(config.bundle.targets).toEqual(["deb", "rpm"]);
  });

  test("the desktop entry passes the link and handles the scheme", () => {
    expect(config.bundle.linux).toEqual({
      deb: { desktopTemplate: "linux/copilot.desktop" },
      rpm: { desktopTemplate: "linux/copilot.desktop" },
    });
    const entry = read("linux/copilot.desktop");
    const lines = entry.trim().split("\n");
    expect(lines[0]).toBe("[Desktop Entry]");
    // `%u`: the link is the program's one argument, which the deep-link plugin reads.
    expect(lines).toContain("Exec={{exec}} %u");
    expect(lines).toContain("MimeType={{mime_type}};");
    // Everything else as Tauri's own template writes it.
    for (const line of [
      "Categories={{categories}}",
      "StartupWMClass={{exec}}",
      "Icon={{icon}}",
      "Name={{name}}",
      "Terminal=false",
      "Type=Application",
    ]) {
      expect(lines).toContain(line);
    }
    expect(entry).not.toMatch(/%[UfF]/);
    // Ends the app that stays without a window (`src/background.rs`).
    expect(lines).toContain("Actions=Quit");
    expect(entry).toContain("[Desktop Action Quit]\nExec={{exec}} --quit\nName=Quit\n");
  });

  test("one app runs: a second start hands its link over and exits", () => {
    expect(crates("[dependencies]")).toContain("tauri-plugin-single-instance");
    expect(manifest).toContain(
      'tauri-plugin-single-instance = { version = "2.5.5", features = ["deep-link"] }'
    );
    // Registered before every other plugin (the shell's), so the second start goes no further.
    const single = main.indexOf("tauri_plugin_single_instance::init");
    expect(single).toBeGreaterThan(0);
    expect(single).toBeLessThan(
      main.indexOf('copilot_native::configure(builder, "Copilot for Linux")')
    );
    expect(main).toContain("links::focus(app);");
  });

  test("an AppImage registers itself for the scheme; the .deb never does", () => {
    const links = read("src/links.rs");
    expect(main).toMatch(/\.setup\(\|app\| \{[^}]*links::register\(app\);/);
    expect(links).toContain("if !appimage(app.env().appimage.as_deref()) {");
    expect(links).toContain("handle.deep_link().register_all()");
  });
});

describe("microphone", () => {
  test("turns on WebKitGTK media streams in setup, before the first page commits", () => {
    expect(main).toMatch(/\.setup\(\|app\| \{\s*microphone::enable\(app\)\?;/);
    expect(read("src/microphone.rs")).toContain("settings.set_enable_media_stream(true);");
  });

  test("links WebKitGTK directly, for its settings", () => {
    expect(crates("[dependencies]")).toContain("webkit2gtk");
  });
});

describe("workspace", () => {
  test("the app and the shell build outside the root Cargo workspace and inside the pnpm workspace", () => {
    expect(read("../../Cargo.toml")).toContain(
      'exclude = ["apps/apk", "apps/dca", "packages/native", "packages/plugin-kit"]'
    );
    expect(read("../../pnpm-workspace.yaml")).toMatch(/^ {2}- apps\/dca$/m);
  });
});
