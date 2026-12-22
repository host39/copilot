// The Android job of the CI workflow that builds both apps (.github/workflows/native.yml): its runner,
// what it builds, signs, checks, and uploads. The triggers and the release are tested in apps/dap.

import { readFileSync } from "node:fs";
import { describe, expect, test } from "@rstest/core";
import { parse } from "yaml";

type Step = {
  name?: string;
  if?: string;
  uses?: string;
  run?: string;
  with?: Record<string, unknown>;
  env?: Record<string, string>;
};
type Job = {
  "runs-on": string;
  steps: Step[];
  needs?: string[];
  if?: string;
  permissions?: Record<string, string>;
};
type Workflow = {
  on: {
    push: { branches: string[]; tags: string[]; paths: string[] };
    pull_request: { paths: string[] };
    workflow_dispatch: unknown;
  };
  concurrency: { "cancel-in-progress": string };
  permissions: Record<string, string>;
  jobs: Record<string, Job>;
};

const read = (file: string) => readFileSync(file, "utf8");

const workflow = parse(read("../../.github/workflows/native.yml")) as Workflow;
const android = workflow.jobs["app-android"];

/** A GitHub Actions expression as the workflow writes it: `${{ body }}`. */
const expression = (body: string) => `\${{ ${body} }}`;

/** Every shell command a job runs, in order. */
function scripts(job: Job): string {
  return job.steps.map((step) => step.run ?? "").join("\n");
}

function uploads(job: Job): Step[] {
  return job.steps.filter((step) => step.uses?.startsWith("actions/upload-artifact@"));
}

/** The `tauri:build` script of the Android app. */
function build(): string {
  return JSON.parse(read("package.json")).scripts["tauri:build"];
}

describe("app-android", () => {
  test("builds on the standard runner with Java 21 and the preinstalled NDK 29", () => {
    expect(android["runs-on"]).toBe("ubuntu-latest");
    const java = android.steps.find((step) => step.uses?.startsWith("actions/setup-java@"));
    expect(java?.with).toMatchObject({ distribution: "temurin", "java-version": "21" });
    expect(scripts(android)).toContain("-name '29.*'");
    expect(scripts(android)).toMatch(
      /rustup toolchain install stable .*--target aarch64-linux-android/
    );
  });

  test("builds a release APK for arm64 only, the way its tauri:build script does", () => {
    expect(scripts(android)).toContain("pnpm --filter @copilot/apk tauri:build");
    expect(build()).toContain("tauri android build --apk --target aarch64");
    expect(build()).not.toContain("--debug");
  });

  test("tag builds sign with the release keystore from the secrets, and fail without it", () => {
    const keystore = android.steps.find((step) => step.name === "Release keystore");
    expect(keystore?.if).toBe("startsWith(github.ref, 'refs/tags/')");
    expect(keystore?.env).toMatchObject({
      KEYSTORE_BASE64: `\${{ secrets.ANDROID_KEYSTORE_BASE64 }}`,
    });
    expect(keystore?.run).toContain("exit 1");
    expect(keystore?.run).toContain('echo "ANDROID_KEYSTORE_PATH=$RUNNER_TEMP/release.jks"');
    const build = android.steps.find((step) => step.name === "Build the arm64 APK");
    for (const secret of [
      "ANDROID_KEYSTORE_PASSWORD",
      "ANDROID_KEY_ALIAS",
      "ANDROID_KEY_PASSWORD",
    ]) {
      // Only tag builds see the passwords; every other build gets an empty value.
      expect(build?.env?.[secret]).toBe(
        `\${{ startsWith(github.ref, 'refs/tags/') && secrets.${secret} || '' }}`
      );
    }
    const gradle = readFileSync("gen/android/app/build.gradle.kts", "utf8");
    expect(gradle).toContain('System.getenv("ANDROID_KEYSTORE_PATH")');
    expect(gradle).toContain(
      'signingConfig = signingConfigs.getByName(if (releaseKeystore != null) "release" else "debug")'
    );
  });

  test("checks the signature (release on tags, debug otherwise), arm64 only, and the package", () => {
    const commands = scripts(android);
    expect(commands).toContain('apksigner" verify --print-certs');
    expect(commands).toContain("grep -q 'CN=Android Debug'");
    expect(commands).toContain('echo "::error::The tag build is signed with a debug key"');
    expect(commands).toContain("Signer certificate SHA-256");
    expect(commands).toContain(
      'test "$(cut -d/ -f2 "$RUNNER_TEMP/libs.txt" | sort -u)" = arm64-v8a'
    );
    expect(commands).toContain("grep -qx 'lib/arm64-v8a/libcopilot_apk_lib.so'");
    expect(commands).toContain("grep -qx 'lib/arm64-v8a/libreader.so'");
    expect(commands).toContain("grep -qE ':extractNativeLibs\\(0x[0-9a-f]+\\)=true'");
    expect(commands).toContain("package: name='com.host39.copilot' ");
  });

  test("checks that the APK asks for the microphone and not for the camera", () => {
    const commands = scripts(android);
    for (const permission of ["RECORD_AUDIO", "MODIFY_AUDIO_SETTINGS"]) {
      expect(commands).toContain(
        `grep -qx "uses-permission: name='android.permission.${permission}'"`
      );
    }
    // `set -e` ignores a failed `! grep`, so the camera check needs an explicit exit.
    expect(commands).toContain(
      'if grep -q "android.permission.CAMERA" "$RUNNER_TEMP/badging.txt"; then'
    );
    expect(commands).not.toContain("! grep");
  });

  test("checks that the APK turns off backup and device transfer", () => {
    const commands = scripts(android);
    expect(commands).toContain('aapt2" dump xmltree --file AndroidManifest.xml "$apk"');
    expect(commands).toContain("grep -qE ':allowBackup\\(0x[0-9a-f]+\\)=false'");
    expect(commands).toContain("grep -qE ':dataExtractionRules\\(0x[0-9a-f]+\\)=@0x[0-9a-f]+'");
  });

  test("checks that copilot://oauth/done reaches the APK, with the manifest as committed", () => {
    const commands = scripts(android);
    expect(commands).toContain(`grep -qE ':scheme\\(0x[0-9a-f]+\\)="copilot"'`);
    expect(commands).toContain(`grep -qE ':host\\(0x[0-9a-f]+\\)="oauth"'`);
    expect(commands).toContain(`grep -qE ':path\\(0x[0-9a-f]+\\)="/done"'`);
    expect(commands).toContain(
      "git diff --exit-code -- apps/apk/gen/android/app/src/main/AndroidManifest.xml"
    );
  });

  test("uploads the APK as an artifact", () => {
    expect(uploads(android).map((step) => step.with)).toEqual([
      expect.objectContaining({ path: expression("steps.apk.outputs.apk"), archive: false }),
    ]);
  });
});
