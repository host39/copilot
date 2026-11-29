// The native shell's configuration: what it bundles, its Content-Security-Policy (the web app's
// policy with API traffic on IPC), and the capability that scopes every plugin it ships.

import { readFileSync } from "node:fs";
import { describe, expect, test } from "@rstest/core";

const read = (file: string) => readFileSync(file, "utf8");

type Permission = string | { identifier: string; allow?: { url: string }[] };

const config = JSON.parse(read("src-tauri/tauri.conf.json")) as {
  productName: string;
  version: string;
  identifier: string;
  build: Record<string, unknown>;
  app: {
    withGlobalTauri: boolean;
    windows: Record<string, unknown>[];
    security: Record<string, unknown> & { csp: string };
  };
};

const capability = JSON.parse(read("src-tauri/capabilities/default.json")) as {
  windows: string[];
  permissions: Permission[];
};

/** A policy as its directives, each with its sources in order. */
function directives(policy: string): Map<string, string[]> {
  const parsed = new Map<string, string[]>();
  for (const part of policy.split(";")) {
    const [name, ...sources] = part.trim().split(/\s+/);
    if (name) parsed.set(name, sources);
  }
  return parsed;
}

/** The policy the server sends with the web bundle (`CSP` in `apps/api/src/routes/web.rs`). */
function webPolicy(): string {
  const source = read("../api/src/routes/web.rs");
  const literal = /pub const CSP: &str = "((?:[^"\\]|\\\n|\\.)*)";/.exec(source)?.[1];
  if (literal === undefined) throw new Error("CSP not found in web.rs");
  return literal.replace(/\\\n\s*/g, "");
}

function permission(identifier: string): Permission | undefined {
  return capability.permissions.find(
    (entry) => (typeof entry === "string" ? entry : entry.identifier) === identifier
  );
}

function scope(identifier: string): string[] {
  const entry = permission(identifier);
  return typeof entry === "object" ? (entry.allow ?? []).map((rule) => rule.url) : [];
}

describe("app", () => {
  test("is Copilot under the identifier com.host39.copilot, versioned by package.json", () => {
    expect(config.productName).toBe("Copilot");
    expect(config.identifier).toBe("com.host39.copilot");
    expect(config.version).toBe("../package.json");
    expect(JSON.parse(read("package.json")).version).toMatch(/^\d+\.\d+\.\d+$/);
  });

  test("bundles the web app's production build and develops against its dev server", () => {
    expect(config.build).toMatchObject({
      beforeDevCommand: "pnpm --filter @copilot/web dev",
      devUrl: "http://localhost:4000",
      beforeBuildCommand: "pnpm --filter @copilot/web build",
      frontendDist: "../../web/dist",
    });
  });

  test("keeps the default http scheme, so localStorage (server URL and token) never moves", () => {
    for (const window of config.app.windows) expect(window.useHttpsScheme ?? false).toBe(false);
    expect(config.app.withGlobalTauri).toBe(false);
  });

  test("the Android project uses the same identifier for its Kotlin package and application id", () => {
    const gradle = read("src-tauri/gen/android/app/build.gradle.kts");
    expect(gradle).toContain('namespace = "com.host39.copilot"');
    expect(gradle).toContain('applicationId = "com.host39.copilot"');
    expect(
      read("src-tauri/gen/android/app/src/main/java/com/host39/copilot/MainActivity.kt")
    ).toMatch(/^package com\.host39\.copilot$/m);
  });
});

describe("android", () => {
  const gradle = read("src-tauri/gen/android/app/build.gradle.kts");
  const activity = read(
    "src-tauri/gen/android/app/src/main/java/com/host39/copilot/MainActivity.kt"
  );

  test("release APKs use the release keystore when CI provides one, else the debug key", () => {
    // The release block is the last build type, so it runs to the end of `buildTypes`.
    const release = gradle.split('getByName("release") {')[1]?.split("compileOptions")[0] ?? "";
    expect(release).toContain(
      'signingConfig = signingConfigs.getByName(if (releaseKeystore != null) "release" else "debug")'
    );
    // The keystore and its passwords come from the environment, never from the repository.
    const signing = gradle.split("signingConfigs {")[1]?.split("buildTypes")[0] ?? "";
    for (const variable of [
      "ANDROID_KEYSTORE_PASSWORD",
      "ANDROID_KEY_ALIAS",
      "ANDROID_KEY_PASSWORD",
    ]) {
      expect(signing).toContain(`System.getenv("${variable}")`);
    }
    expect(gradle).not.toMatch(/storePassword = "/);
  });

  test("release APKs keep cleartext off in the WebView; API calls go through the plugin", () => {
    expect(gradle).toContain('manifestPlaceholders["usesCleartextTraffic"] = "false"');
    const release = gradle.split('getByName("release") {')[1]?.split("compileOptions")[0] ?? "";
    expect(release).not.toContain("usesCleartextTraffic");
  });

  test("asks only for the network and the microphone, and never for the camera", () => {
    const manifest = read("src-tauri/gen/android/app/src/main/AndroidManifest.xml");
    const permissions = [...manifest.matchAll(/<uses-permission android:name="([^"]+)"/g)];
    expect(permissions.map((match) => match[1])).toEqual([
      "android.permission.INTERNET",
      "android.permission.RECORD_AUDIO",
      "android.permission.MODIFY_AUDIO_SETTINGS",
    ]);
    // Undeclared, CAMERA needs no grant for photos from <input capture> (the camera app takes them).
    expect(manifest).not.toMatch(/<uses-permission[^>]*CAMERA/);
    // Devices without a microphone can still install the app.
    expect(manifest).toContain(
      '<uses-feature android:name="android.hardware.microphone" android:required="false" />'
    );
  });

  test("turns off backup and device transfer, which would copy the stored session token", () => {
    const manifest = read("src-tauri/gen/android/app/src/main/AndroidManifest.xml");
    const application = /<application\b[^>]*>/.exec(manifest)?.[0] ?? "";
    expect(application).toContain('android:allowBackup="false"');
    expect(application).toContain('android:fullBackupContent="false"');
    expect(application).toContain('android:dataExtractionRules="@xml/data_extraction_rules"');

    const rules = read("src-tauri/gen/android/app/src/main/res/xml/data_extraction_rules.xml");
    expect(rules).not.toContain("<include");
    const domains = [
      "root",
      "file",
      "database",
      "sharedpref",
      "external",
      "device_root",
      "device_file",
      "device_database",
      "device_sharedpref",
    ];
    for (const section of ["cloud-backup", "device-transfer"]) {
      const body = rules.split(`<${section}>`)[1]?.split(`</${section}>`)[0] ?? "";
      const excluded = [...body.matchAll(/<exclude domain="([a-z_]+)" path="\." \/>/g)].map(
        (match) => match[1]
      );
      expect(excluded).toEqual(domains);
    }
  });

  test("the page sits between the system bars and above the keyboard", () => {
    expect(activity).toContain("enableEdgeToEdge()");
    expect(activity).toContain("setOnApplyWindowInsetsListener");
    for (const inset of ["systemBars()", "displayCutout()", "ime()"]) {
      expect(activity).toContain(`WindowInsetsCompat.Type.${inset}`);
    }
    expect(activity).toContain("view.setPadding(bars.left, bars.top, bars.right, bars.bottom)");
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
    const identifiers = capability.permissions.map((entry) =>
      typeof entry === "string" ? entry : entry.identifier
    );
    expect(identifiers.sort()).toEqual([
      "allow-save-file",
      "core:app:allow-exit",
      "core:app:default",
      "core:event:allow-listen",
      "core:event:allow-unlisten",
      "deep-link:allow-get-current",
      "http:default",
      "opener:allow-open-url",
    ]);
  });

  test("gives the web view no file system or dialog commands of its own", () => {
    // Downloads go through the app's `save_file` command, which always asks with the save dialog.
    const identifiers = capability.permissions.map((entry) =>
      typeof entry === "string" ? entry : entry.identifier
    );
    expect(identifiers.filter((id) => /^(fs|dialog):/.test(id))).toEqual([]);
    expect(read("src-tauri/build.rs")).toContain(
      'tauri_build::AppManifest::new().commands(&["save_file"])'
    );
  });

  test("lets the HTTP plugin reach any server the user connects to, on any port", () => {
    // `http://*` alone would not match a URL with a port (`http://192.168.1.10:3000`).
    expect(scope("http:default")).toEqual(["http://*:*", "https://*:*"]);
  });

  test("opens only web and mail links in other apps", () => {
    expect(scope("opener:allow-open-url")).toEqual(["http://*", "https://*", "mailto:*"]);
  });

  test("ships only the deep-link, HTTP, opener, dialog, and file system plugins, and the navigation guard", () => {
    const manifest = read("src-tauri/Cargo.toml");
    const dependencies = manifest.split("[dependencies]")[1]?.split(/^\[/m)[0] ?? "";
    const crates = [...dependencies.matchAll(/^([a-z0-9_-]+)\s*=/gm)].map((match) => match[1]);
    expect(crates).toEqual([
      "percent-encoding",
      "serde_json",
      "tauri",
      "tauri-plugin-deep-link",
      "tauri-plugin-dialog",
      "tauri-plugin-fs",
      "tauri-plugin-http",
      "tauri-plugin-opener",
    ]);
    const plugins = [...read("src-tauri/src/lib.rs").matchAll(/\.plugin\((\w+)::init\(\)\)/g)];
    expect(plugins.map((match) => match[1])).toEqual([
      "tauri_plugin_deep_link",
      "tauri_plugin_http",
      "tauri_plugin_opener",
      "tauri_plugin_dialog",
      "tauri_plugin_fs",
      "navigation",
    ]);
  });
});

describe("deep links", () => {
  const plugin = (
    config as unknown as {
      plugins: {
        "deep-link": {
          desktop: { schemes: string[] };
          mobile: Record<string, unknown>[];
        };
      };
    }
  ).plugins["deep-link"];
  const lib = read("src-tauri/src/lib.rs");
  const manifest = read("src-tauri/gen/android/app/src/main/AndroidManifest.xml");

  test("the apps take the copilot scheme, on Android only for copilot://oauth/done", () => {
    expect(plugin.desktop).toEqual({ schemes: ["copilot"] });
    expect(plugin.mobile).toEqual([
      { scheme: ["copilot"], host: "oauth", path: ["/done"], appLink: false },
    ]);
  });

  test("the web app builds and reads the links of that scheme, host, and path", () => {
    const appLink = read("../web/src/routes/settings/tool-server/app-link.ts");
    expect(appLink).toContain('export const APP_SCHEME = "copilot";');
    expect(appLink).toContain("const LINK_BASE = `${APP_SCHEME}://oauth/done`;");
  });

  test("Android's main activity takes the link in the intent filter the plugin's build writes", () => {
    // tauri-plugin-deep-link's build script rewrites this block from the configuration on every
    // Android build; committing what it writes keeps the build from changing the project.
    const marker = "            <!-- DEEP LINK PLUGIN. AUTO-GENERATED. DO NOT REMOVE. -->";
    const blank = " ".repeat(16);
    const block = [
      marker,
      "            <intent-filter >",
      '                <action android:name="android.intent.action.VIEW" />',
      "                <!-- ChromeOS ARC++ uses a different action for deep links -->",
      '                <action android:name="org.chromium.arc.intent.action.VIEW" />',
      '                <category android:name="android.intent.category.DEFAULT" />',
      '                <category android:name="android.intent.category.BROWSABLE" />',
      '                <data android:scheme="copilot" />',
      '                <data android:host="oauth" />',
      '                <data android:path="/done" />',
      blank,
      blank,
      blank,
      "            </intent-filter>",
      marker,
      "        </activity>",
    ].join("\n");
    expect(manifest).toContain(block);
    // One activity, which a link reaches while it runs instead of starting another.
    const activity = /<activity\b[^>]*>/.exec(manifest)?.[0] ?? "";
    expect(manifest.match(/<activity\b/g)).toHaveLength(1);
    expect(activity).toContain('android:launchMode="singleTask"');
    expect(activity).toContain('android:exported="true"');
    // No App Links: nothing asks Android to verify a web domain.
    expect(manifest).not.toContain("autoVerify");
  });

  test("the .deb and the AppImage's desktop entry passes the link and handles the scheme", () => {
    const linux = (config as unknown as { bundle: { linux: Record<string, unknown> } }).bundle
      .linux;
    expect(linux).toEqual({
      deb: { desktopTemplate: "linux/copilot.desktop" },
      rpm: { desktopTemplate: "linux/copilot.desktop" },
    });
    const entry = read("src-tauri/linux/copilot.desktop");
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
  });

  test("on the desktop, one app runs: a second start hands its link over and exits", () => {
    const manifest = read("src-tauri/Cargo.toml");
    const desktop =
      manifest.split(
        `[target.'cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))'.dependencies]`
      )[1] ?? "";
    expect(desktop.split(/^\[/m)[0]).toContain(
      'tauri-plugin-single-instance = { version = "2.5.5", features = ["deep-link"] }'
    );
    // Registered before every other plugin, so the second start goes no further.
    const single = lib.indexOf("tauri_plugin_single_instance::init");
    expect(single).toBeGreaterThan(0);
    expect(single).toBeLessThan(lib.indexOf(".plugin(tauri_plugin_deep_link::init())"));
    expect(lib).toMatch(
      /#\[cfg\(desktop\)\]\s*let builder = builder\.plugin\(tauri_plugin_single_instance/
    );
    expect(lib).toContain("links::focus(app);");
  });

  test("an AppImage registers itself for the scheme; the .deb never does", () => {
    const links = read("src-tauri/src/links.rs");
    expect(lib).toMatch(/#\[cfg\(target_os = "linux"\)\]\s*links::register\(_app\);/);
    expect(links).toContain("if !appimage(app.env().appimage.as_deref()) {");
    expect(links).toContain("handle.deep_link().register_all()");
  });

  test("the page may read links and nothing more of the plugin", () => {
    const identifiers = capability.permissions.map((entry) =>
      typeof entry === "string" ? entry : entry.identifier
    );
    expect(identifiers.filter((id) => id.startsWith("deep-link:"))).toEqual([
      "deep-link:allow-get-current",
    ]);
    expect(identifiers.filter((id) => id.startsWith("core:event:"))).toEqual([
      "core:event:allow-listen",
      "core:event:allow-unlisten",
    ]);
  });
});

describe("navigation", () => {
  const navigation = read("src-tauri/src/navigation.rs");

  test("the main web view stays on the bundle; other web links open in the system browser", () => {
    // The rules themselves have Rust unit tests (`navigation.rs`).
    expect(navigation).toContain('"tauri" => url.host_str() == Some("localhost")');
    expect(navigation).toContain('"http" => url.host_str() == Some("tauri.localhost")');
    expect(navigation).toContain("webview.opener().open_url(url.as_str(), None::<&str>)");
    // The dev server is allowed only under `tauri dev`, never in a built app.
    expect(navigation).toContain("let dev = if tauri::is_dev() {");
  });
});

describe("microphone", () => {
  const lib = read("src-tauri/src/lib.rs");
  const microphone = read("src-tauri/src/microphone.rs");

  test("every permission request of the web view goes to the microphone-only answer", () => {
    expect(lib).toContain(".on_permission_request(|_, kind| microphone::answer(kind))");
    // The answer itself has Rust unit tests: allow the microphone, deny every other kind.
    expect(microphone).toMatch(
      /match kind \{\s*PermissionKind::Microphone => PermissionResponse::Allow,\s*_ => PermissionResponse::Deny,\s*\}/
    );
  });

  test("Linux turns on WebKitGTK media streams in setup, before the first page commits", () => {
    expect(lib).toMatch(
      /\.setup\(\|_app\| \{\s*#\[cfg\(target_os = "linux"\)\]\s*microphone::enable\(_app\)\?;/
    );
    expect(microphone).toContain("settings.set_enable_media_stream(true);");
  });

  test("only Linux builds link WebKitGTK directly, for its settings", () => {
    const manifest = read("src-tauri/Cargo.toml");
    const linux = manifest.split(`[target.'cfg(target_os = "linux")'.dependencies]`)[1] ?? "";
    const crates = [...linux.split(/^\[/m)[0].matchAll(/^([a-z0-9-]+)\s*=/gm)].map(
      (match) => match[1]
    );
    expect(crates).toEqual(["webkit2gtk"]);
  });
});

describe("workspace", () => {
  test("the shell builds outside the root Cargo workspace and inside the pnpm workspace", () => {
    expect(read("../../Cargo.toml")).toContain('exclude = ["apps/native/src-tauri"]');
    expect(read("../../pnpm-workspace.yaml")).toMatch(/^ {2}- apps\/native$/m);
  });
});
