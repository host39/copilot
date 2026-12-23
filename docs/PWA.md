# Progressive Web App

The web app can be installed from the browser (Chrome and Edge on Android, Linux, macOS and Windows) and starts without a connection. There is no setting to turn on; it needs HTTPS or `localhost`.

## What It Does

| Part | File |
| --- | --- |
| Name, colors and icons of the installed app | `apps/web/public/manifest.webmanifest`, `apps/web/public/icons/` |
| Service worker | `apps/web/pwa/worker.js` |
| Build step that gives the worker the list of files | `apps/web/pwa/plugin.ts` |
| Registration and the check for a new release | `apps/web/src/pwa/release.ts` |
| "A new version is ready" | `apps/web/src/components/UpdateNotice/UpdateNotice.tsx` |

- **Pages** come from the server first. The saved page is used when the server is away, answers `5xx`, or takes longer than 3 seconds, so an update shows at once and nobody is stuck on an old release.
- **Files under `/static/`** have the hash of their content in their name, so the saved copy is always right and is used first. Files over 4 MB are saved when the app first loads them.
- **A page that stays open** asks for a new release when it becomes visible, at most once an hour, and offers a reload. It never reloads by itself, because that could lose something the person is typing.
- The files of the previous release stay until the next update, so an open page can still load its remaining parts.

The worker is not registered in development or in the Tauri apps, which carry their own files.

## What Works Offline

The app opens and says that the server cannot be reached. Its data needs the server and is not kept in the browser.

## What Is Never Saved

The worker saves only files of the build, which are the same for everybody. It does not touch requests to the server's own paths (`serverPaths` in `rsbuild.config.ts`), to other servers, or any write. So no answer that belongs to an account is in the browser's cache, and signing out has nothing to clear there. `apps/web/pwa/worker.check.mjs` checks this.

**Add every path the server answers itself to `serverPaths`**, such as a download or a sign-in callback. A path that is missing there gets the saved page when the server is slow or away.

An app that keeps a person's data for offline use does that itself, in IndexedDB and never in the service worker:

- Key it by the account, and delete it at sign-out.
- With end-to-end encryption on, store only the sealed records the server also has. Decrypted data stays in memory.
- Show that the data is saved and may be old.

## Serving It

Send `/service-worker.js`, `/manifest.webmanifest` and `index.html` with `Cache-Control: no-cache`, and `/static/` with `public, max-age=31536000, immutable`. A Content Security Policy needs `worker-src 'self'`, `manifest-src 'self'` and `connect-src 'self'` where `default-src` does not already allow them. The server does this itself (`packages/routes/src/routes/web.rs`).
