// The Android app's configuration: what it bundles, its Content-Security-Policy (the web app's
// policy with API traffic on IPC), the capability that scopes every plugin it ships, and the
// Android project (gen/android). The shell it shares with the Linux app is tested in apps/dap.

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
  bundle: Record<string, unknown>;
  plugins: {
    "deep-link": { desktop: { schemes: string[] }; mobile: Record<string, unknown>[] };
  };
};

const capability = JSON.parse(read("capabilities/default.json")) as {
  windows: string[];
  permissions: Permission[];
};

const manifest = read("Cargo.toml");
const androidManifest = read("gen/android/app/src/main/AndroidManifest.xml");
const gradle = read("gen/android/app/build.gradle.kts");
const activity = read("gen/android/app/src/main/java/com/host39/copilot/MainActivity.kt");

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

  test("keeps the default http scheme, so localStorage (server URL and token) never moves", () => {
    for (const window of config.app.windows) expect(window.useHttpsScheme ?? false).toBe(false);
    expect(config.app.withGlobalTauri).toBe(false);
  });

  test("starts the shared shell from the Android entry point", () => {
    expect(read("src/lib.rs")).toMatch(
      /#\[cfg_attr\(mobile, tauri::mobile_entry_point\)\]\s*pub fn run\(\) \{\s*copilot_native::configure\(tauri::Builder::default\(\)\)/
    );
    expect(manifest).toContain('name = "copilot_apk_lib"');
    // Tauri's build script reads a plugin's permissions only from the app's own dependencies.
    for (const plugin of ["tauri-plugin-deep-link", "tauri-plugin-http", "tauri-plugin-opener"]) {
      expect(manifest).toMatch(new RegExp(`^${plugin} = `, "m"));
    }
  });

  test("the Android project uses the same identifier for its Kotlin package and application id", () => {
    expect(gradle).toContain('namespace = "com.host39.copilot"');
    expect(gradle).toContain('applicationId = "com.host39.copilot"');
    expect(activity).toMatch(/^package com\.host39\.copilot$/m);
  });
});

describe("android", () => {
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
    const permissions = [...androidManifest.matchAll(/<uses-permission android:name="([^"]+)"/g)];
    expect(permissions.map((match) => match[1])).toEqual([
      "android.permission.INTERNET",
      "android.permission.RECORD_AUDIO",
      "android.permission.MODIFY_AUDIO_SETTINGS",
    ]);
    // Undeclared, CAMERA needs no grant for photos from <input capture> (the camera app takes them).
    expect(androidManifest).not.toMatch(/<uses-permission[^>]*CAMERA/);
    // Devices without a microphone can still install the app.
    expect(androidManifest).toContain(
      '<uses-feature android:name="android.hardware.microphone" android:required="false" />'
    );
  });

  test("turns off backup and device transfer, which would copy the stored session token", () => {
    const application = /<application\b[^>]*>/.exec(androidManifest)?.[0] ?? "";
    expect(application).toContain('android:allowBackup="false"');
    expect(application).toContain('android:fullBackupContent="false"');
    expect(application).toContain('android:dataExtractionRules="@xml/data_extraction_rules"');

    const rules = read("gen/android/app/src/main/res/xml/data_extraction_rules.xml");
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
    expect(identifiers().sort()).toEqual([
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
    // Downloads go through the shell's `save_file` command, which always asks with the save dialog.
    expect(identifiers().filter((id) => /^(fs|dialog):/.test(id))).toEqual([]);
    expect(read("build.rs")).toContain('tauri_build::AppManifest::new().commands(&["save_file"])');
  });

  test("lets the HTTP plugin reach any server the user connects to, on any port", () => {
    expect(scope("http:default")).toEqual(["http://*:*", "https://*:*"]);
  });

  test("opens only web and mail links in other apps", () => {
    expect(scope("opener:allow-open-url")).toEqual(["http://*", "https://*", "mailto:*"]);
  });
});

describe("deep links", () => {
  test("the app takes copilot://oauth/done only (the desktop scheme serves `tauri android dev`)", () => {
    expect(config.plugins["deep-link"].mobile).toEqual([
      { scheme: ["copilot"], host: "oauth", path: ["/done"], appLink: false },
    ]);
    expect(config.plugins["deep-link"].desktop).toEqual({ schemes: ["copilot"] });
  });

  test("the main activity takes the link in the intent filter the plugin's build writes", () => {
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
    expect(androidManifest).toContain(block);
    // One activity, which a link reaches while it runs instead of starting another.
    const main = /<activity\b[^>]*>/.exec(androidManifest)?.[0] ?? "";
    expect(androidManifest.match(/<activity\b/g)).toHaveLength(1);
    expect(main).toContain('android:launchMode="singleTask"');
    expect(main).toContain('android:exported="true"');
    // No App Links: nothing asks Android to verify a web domain.
    expect(androidManifest).not.toContain("autoVerify");
  });
});

describe("workspace", () => {
  test("the app builds outside the root Cargo workspace and inside the pnpm workspace", () => {
    expect(read("../../Cargo.toml")).toContain(
      'exclude = ["apps/apk", "apps/dap", "packages/native"]'
    );
    expect(read("../../pnpm-workspace.yaml")).toMatch(/^ {2}- apps\/apk$/m);
  });
});
