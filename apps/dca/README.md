# Copilot for Linux

The Linux app: the shared shell ([`packages/native`](../../packages/native/README.md)) in one window, bundled as a `.deb`, an AppImage, and an `.rpm`. Security, sign-in links, the microphone, CI, and the shared device checklist are in the shell's README; this one covers what only Linux has.

## Layout

| Path | What it is |
| --- | --- |
| `package.json` | `@copilot/dca`: the Tauri CLI (`pnpm --filter @copilot/dca tauri ...`) and the configuration tests |
| `Cargo.toml` | The `copilot-dca` crate (its binary is `copilot-dca`), with its own `Cargo.lock`; outside the root Cargo workspace |
| `tauri.conf.json` | Name (`Copilot`), identifier (`com.host39.copilot`), version (from `package.json`), the web build it bundles, the window, the Content-Security-Policy, the desktop entry, and the `copilot` scheme |
| `capabilities/default.json` | Everything the page may ask of the shell (the shell's README, "Security") |
| `build.rs` | The app manifest: the shell's commands get permissions like those of a plugin (`allow-api`, `allow-cancel`, `allow-save-file`), and so do the commands of `src/programs` and `src/background.rs` (`programs:default`, `background:default`) |
| `src/main.rs` | Registers the single-instance plugin first, then the shell, then turns on the microphone and registers an AppImage for links, and starts the app |
| `src/links.rs` | `copilot://` links: the window comes forward when a link reaches the running app, and an AppImage registers itself for the scheme, with unit tests |
| `src/programs/` | The tool servers of this computer: the saved programs (`store.rs`), the running ones (`process.rs`), and the commands and the dialog the page uses them through (`mod.rs`), with unit tests |
| `src/background.rs` | Keeps the app running when its window is closed, if the user wants that, and ends it with `--quit`, with unit tests |
| `src/microphone.rs` | WebKitGTK's media stream setting, so the page has `navigator.mediaDevices` |
| `linux/copilot.desktop` | The desktop entry template of the `.deb`, the `.rpm`, and the AppImage: Tauri's own, with `%u` after `Exec`, so a link reaches the app, and Quit in the icon's menu |
| `test/config.test.ts` | The app's configuration and the shell's: identifier, CSP, capability scopes, plugin list, the microphone wiring, and the desktop links (scheme, desktop entry, single instance) |
| `test/workflow.test.ts` | The CI workflow's triggers, its Linux job, and the release |

## Run and Build

| Command | What it does |
| --- | --- |
| `make dev-desktop` | Starts the web dev server on port 4000 and opens the app on it, with live reload. Run the API too (`make dev-api`) and connect to `http://localhost:4000`, which passes requests on to it |
| `pnpm --filter @copilot/dca tauri:build` | `target/tauri/release/bundle/deb/Copilot_<version>_amd64.deb`. `pnpm --filter @copilot/dca tauri build` without `--bundles` also builds the `.rpm` and the AppImage |
| `pnpm --filter @copilot/dca test` | The configuration tests (part of `make check`; no WebKitGTK needed) |

Build the `.deb` on the oldest distribution you want to support: it requires that system's glibc or newer. CI builds it on Ubuntu 24.04.

## Sign-In Links

**AppImage caveats.** Nothing installs an AppImage, so the scheme is unknown to the desktop until the AppImage has run once. The registration names the AppImage's path at that start: after moving or renaming the file, links open nothing until it runs again from its new place (an AppImage launcher such as AppImageLauncher or Gear Lever registers its own entry instead). Only the AppImage registers: its `xdg-mime default` is a per-user choice (`~/.config/mimeapps.list`) that outranks the `.deb`'s system entry, and the `.deb` never writes one. So once an AppImage has run, a link starts the AppImage whenever no Copilot runs, even when the `.deb` started later; a running copy of either kind still receives the link through the single-instance handoff. Among several AppImages, the latest to start owns the scheme. To give it back to the `.deb`, run `xdg-mime default Copilot.desktop x-scheme-handler/copilot` and delete `~/.local/share/applications/copilot-dca-handler.desktop` (the next AppImage start takes the scheme again). Without `xdg-mime` (`xdg-utils`), nothing is registered and the code is the way in.

**Trying it on a desktop.** A link given as the program's one argument reaches the running app, as the browser's would: `copilot-dca 'copilot://oauth/done?server=<id>&state=<state>#ABCD-EFGH'` (from `make dev-desktop`, the binary is `target/tauri/debug/copilot-dca`). An unknown or forged link does nothing but log `web.sign-in.link-ignored` in the web view's console.

## Programs as Tool Servers

A user can add a program on this computer that speaks MCP over stdio ([how](../../docs/SELF-HOSTING.md#on-your-own-computer), [why this way](../../docs/adr/011-tools-on-your-computer.md)). The page (`apps/web/src/devices`) keeps the link to the server and passes lines; this crate decides what may run.

- **Saved here only**: `programs.json` in the app's configuration folder (`~/.config/com.host39.copilot`), mode `0600`, each program under its tool server's id with the Copilot server it was added on. Another server never sees or starts it.
- **Allowed by the user**: `save` shows the whole command and its variables in a dialog of the app before it writes anything. Characters that do not show or that turn the text around appear as escapes, only a secret's value (by its variable's name) is left out, and a program too long to show whole is refused. The page gets variable names back, never values.
- **Started without a shell**, in the home folder, with the user's environment and the program's variables. An AppImage's own variables are left out, so the program loads the system's libraries. At most 16 run at once, with those that are ending.
- **Ended with its session**: its stdin closes, then `SIGTERM`, then `SIGKILL`, 2 seconds apart, for its whole process group. A page load ends every program, and quitting the app kills them, also one that is still ending.

## Staying Without a Window

The schedules of an encrypted account run only while an app does ([how](../../docs/encryption.md#schedules)). Keep Running When the Window Is Closed, in Scheduled, writes the empty file `background` in the app's configuration folder. While it is there, closing the window hides it. A second start shows it again, and Quit Copilot or `copilot-dca --quit` ends the app.

## Device Test Checklist

- [ ] **Microphone on the first page.** Right after starting the app, before anything else, tap the microphone in a `fake-audio` chat. Expect: recording starts (not "This browser cannot use a microphone.").
- [ ] **Both bundles record.** Repeat push to talk with the `.deb` and with the AppImage. Expect: both record your voice. If the AppImage cannot start the microphone or records silence while the `.deb` works, the system's GStreamer plugins did not load in it: note it; the fix is `bundle > linux > appimage > bundleMediaFramework: true`, at the cost of a much larger AppImage.
- [ ] **GStreamer packages.** Only on a system where the `.deb` cannot record: note the distribution and the output of `gst-inspect-1.0 pulseaudio`. Ubuntu's `libwebkit2gtk-4.1-0` already pulls in `gstreamer1.0-plugins-good`, which holds the PulseAudio source that PipeWire desktops also serve.
- [ ] **A program as a tool server.** Settings, Tool Servers, Add Tool Server, Program on This Computer: enter `npx` with the arguments `-y` and `@modelcontextprotocol/server-everything`. Expect: a dialog with the whole command; Cancel saves nothing, Allow lists the tools. Turn it on in a chat and use a tool from the app and from a phone. Close the app: the server reads Not Connected on the phone, and no `node` of it is left (`pgrep -fa server-everything`).
