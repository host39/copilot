# Copilot for Android

The Android app: the shared shell ([`packages/native`](../../packages/native/README.md)) in the app's activity, built as an arm64 APK. Security, sign-in links, the microphone, CI, and the shared device checklist are in the shell's README; this one covers what only Android has.

## Layout

| Path | What it is |
| --- | --- |
| `package.json` | `@copilot/apk`: the Tauri CLI (`pnpm --filter @copilot/apk tauri ...`) and the configuration tests |
| `Cargo.toml` | The `copilot-apk` crate, a library (`libcopilot_apk_lib.so`) the activity loads, with its own `Cargo.lock`; outside the root Cargo workspace |
| `tauri.conf.json` | Name (`Copilot`), identifier (`com.host39.copilot`), version (from `package.json`), the web build it bundles, the window, the Content-Security-Policy, and the `copilot://oauth/done` link |
| `capabilities/default.json` | Everything the page may ask of the shell (the shell's README, "Security") |
| `build.rs` | The app manifest: the shell's commands get permissions like those of a plugin (`allow-api`, `allow-cancel`, `allow-save-file`) |
| `src/lib.rs` | The Android entry point: starts the shell |
| `scripts/reader.sh` | Builds the program that reads documents (`packages/documents`) into the APK as `libreader.so`, because Android starts programs only from there. Pass `x86_64` for an emulator |
| `gen/android/` | The Android Studio project from `tauri android init`, committed because it is customized (see [Android Project](#android-project)) |
| `test/config.test.ts` | Identifier, CSP, capability scopes, Android signing, insets, permissions, backup, and the intent filter |
| `test/workflow.test.ts` | The CI workflow's Android job |

## Run and Build

| Command | What it does |
| --- | --- |
| `make dev-apk` | The app on a connected device or emulator, against the web dev server. For a phone that must reach the dev server over the network, run `pnpm --filter @copilot/apk tauri android dev --host`: Tauri sets `TAURI_DEV_HOST`, and the Rsbuild config listens there |
| `pnpm --filter @copilot/apk tauri:build` | `gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk`, for arm64 phones. Install it with `adb install -r <file>` or by opening it on the phone |
| `pnpm --filter @copilot/apk test` | The configuration tests (part of `make check`) |

Android's version code is derived from the version (`major * 1000000 + minor * 1000 + patch`), so bump it for every APK you hand out. Outside tags, each CI runner signs with a debug key of its own, so an APK from a later branch run does not install over one from an earlier run: uninstall first.

## Android Project

The committed project differs from what `tauri android init` writes in five places. Re-apply them after regenerating it (the deep-link plugin's intent filter is not one of them: its build writes the block between the `DEEP LINK PLUGIN` comments in `AndroidManifest.xml` from `tauri.conf.json` on every Android build, and the committed block is what it writes, so a build leaves the project unchanged):

1. `app/build.gradle.kts`: the `release` build type is signed with the release keystore when `ANDROID_KEYSTORE_PATH` is set (CI sets it on tags; see [Release Signing](#release-signing)), and with the SDK's debug key otherwise. A debug-signed APK installs by sideloading; app stores refuse it. Each machine (and each CI runner) has its own debug key, so a debug-signed APK built elsewhere cannot update an installed one in place: uninstall first, which also forgets the stored server and session.
2. `MainActivity.kt` pads the WebView's parent by the system bar, display cutout, and keyboard insets. Android 15 and later draw apps edge to edge, and the WebView does not offset the page by itself.
3. `AndroidManifest.xml` declares `RECORD_AUDIO` and `MODIFY_AUDIO_SETTINGS` and a microphone feature that is not required (the shell's README, "Microphone").
4. `AndroidManifest.xml` turns off backup and device-to-device transfer: `android:allowBackup="false"` and `android:fullBackupContent="false"` (Android 11 and older), and `android:dataExtractionRules="@xml/data_extraction_rules"` (Android 12 and later), whose `res/xml/data_extraction_rules.xml` excludes every domain from `cloud-backup` and `device-transfer`. The WebView keeps its `localStorage` in the app's data folder, and that holds the session token and the server address; a backup restored on another phone would carry a token that still works. After a phone change, connect and sign in again.
5. `app/build.gradle.kts`: `jniLibs.useLegacyPackaging = true`, so that Android installs `libreader.so` as a file that the app can start.

## Release Signing

Tag builds (`v*`) are releases, signed with one release key so every APK of a release line updates the one before it and users can check where it came from. The workflow fails a tag build without the key. Before the first tag:

1. Create the keystore once and keep it (and its passwords) outside the repository; losing it means no update can ever install over the released app again.

   ```bash
   keytool -genkeypair -v -keystore copilot-release.jks -alias copilot -keyalg RSA -keysize 4096 -validity 10000
   ```

2. Add four repository secrets (Settings, Secrets and variables, Actions): `ANDROID_KEYSTORE_BASE64` (`base64 -w0 copilot-release.jks`), `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` (`copilot`), and `ANDROID_KEY_PASSWORD`.
3. Tag a release. The Android job's summary shows the signer's SHA-256 fingerprint (also `keytool -list -v -keystore copilot-release.jks`); publish it here, under "Signer Fingerprint", so users can compare it with `apksigner verify --print-certs`.

Branch, pull request, and manual builds never see the secrets and keep the runner's debug key.

Signer Fingerprint: none yet (no release has been tagged).

Release builds keep `usesCleartextTraffic="false"` for the WebView. That does not affect `http://` servers on the LAN, because API calls leave from Rust, not from the WebView.

Regenerating:

```bash

Release builds keep `usesCleartextTraffic="false"` for the WebView. That does not affect `http://` servers on the LAN, because API calls leave from Rust, not from the WebView.

Regenerating:

```bash
# Icons (also writes the Android launcher icons); then delete the ones the apps do not use
pnpm --filter @copilot/apk tauri icon ../web/public/icons/icon.svg --output ../../packages/native/icons
rm -rf packages/native/icons/ios packages/native/icons/Square*Logo.png packages/native/icons/StoreLogo.png

# Android project (overwrites the four customizations above)
pnpm --filter @copilot/apk tauri android init
```

## Changing the Identifier to `in.host39.copilot`

The app's identifier is `com.host39.copilot`. Tauri also turns the identifier into the Kotlin package of the Android project and into the JNI symbol names of the Rust library, and `in` is a Kotlin keyword, so `package in.host39.copilot` does not compile and setting `"identifier": "in.host39.copilot"` breaks the Android build. To publish the app as `in.host39.copilot`:

1. Leave `identifier` in `tauri.conf.json` at `com.host39.copilot`. It keeps naming the Kotlin package (`app/src/main/java/com/host39/copilot/`), the Gradle `namespace`, and the JNI bindings.
2. In `gen/android/app/build.gradle.kts`, change only the store-facing id: `applicationId = "in.host39.copilot"`. Android identifies the installed app, its data, and its store listing by the application id; the namespace is a build-time detail. The FileProvider authority follows it (`${applicationId}.fileprovider`).
3. Optionally, for the Linux app, add `tauri.linux.conf.json` with `{ "identifier": "in.host39.copilot" }`. It is merged only into Linux builds and names the desktop entry and the data folder (`~/.local/share/in.host39.copilot`).
4. Update the expectations in `test/config.test.ts` (and `apps/dap/test/config.test.ts` after step 3), then build the APK once (CI or `pnpm --filter @copilot/apk tauri:build`) to confirm the Tauri CLI leaves the edited `applicationId` alone.

Do it before handing out the first build, if at all: a different application id is a different app to Android (no in-place update, its own data), and on Linux a different identifier moves the stored server and session.

## Device Test Checklist

- [ ] **Microphone denied.** Tap the microphone, choose "Don't allow" (or turn the permission off in the app's settings). Expect: "Microphone access is blocked. Allow the microphone for Copilot in Android's settings (Apps, Copilot, Permissions), then try again." After allowing it there, the next tap records.
- [ ] **File picker.** Tap Attach files in the composer and pick an image and a PDF together. Expect: Android's picker opens, allows several files, and both appear as chips with upload progress; the message sends. Repeat with Upload in a project's files.
- [ ] **Camera capture.** In the same picker, look for a way to take a photo. Expect today: none, because the attach input has no `capture` attribute and the WebView's picker offers only files; note whether yours does (some phones list a camera app). If a camera button is wanted, it is a small web change (an input with `accept="image/*" capture="environment"`), which wry sends to the camera app without asking for a camera permission.
- [ ] **Back button.** Expect, in this order of precedence: with a dialog open (for example Rename or Delete), back closes it; after moving between pages, back returns to the previous one; on a page opened directly (no history), back goes to the chat list; on the chat list, back leaves the app.
- [ ] **Edge to edge and the keyboard.** Expect: the header sits below the status bar and the camera cutout, nothing hides under the navigation bar, and the composer stays above the keyboard while typing, in portrait and in landscape.
- [ ] **Background and return.** Send `slow long`, switch to another app, and come back after a few seconds. Expect: the reply has continued (or finished) and keeps streaming.
