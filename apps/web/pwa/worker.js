// The service worker: the app starts without a connection, and starts fast with one.
// It only ever saves the files of the build, which are the same for everybody. Requests to the
// server's own paths are left alone, so no answer that belongs to an account is stored here and
// signing out has nothing to clear.

const { version, entries, files, publicFiles, serverPaths } = "__BUILD__";
const PREFIX = "app-files-";
const CACHE = `${PREFIX}${version}`;
const PAGE = "/";
/** How long a page may take before the saved one is shown. */
const PATIENCE = 3000;

/** The page of this build, not the sign-in page of a proxy or the page of another release. */
async function loadPage() {
  const response = await fetch(PAGE, { cache: "reload", redirect: "error" });
  const html = await response.clone().text();
  if (!response.ok || !entries.every((entry) => html.includes(entry))) {
    throw new Error("The server did not send the page of this build.");
  }
  return response;
}

async function install() {
  const page = await loadPage();
  const cache = await caches.open(CACHE);
  try {
    // The names under /static/ change with the content, so the browser's copy is good enough.
    await cache.addAll([
      ...files,
      ...publicFiles.map((file) => new Request(file, { cache: "reload" })),
    ]);
    await cache.put(PAGE, page);
  } catch (error) {
    await caches.delete(CACHE);
    throw error;
  }
  await self.skipWaiting();
}

/** Keeps the files of the release before this one, for pages that are still open. */
async function activate() {
  const old = (await caches.keys()).filter((name) => name.startsWith(PREFIX) && name !== CACHE);
  await Promise.all(old.slice(0, -1).map((name) => caches.delete(name)));
  const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  for (const page of pages) page.postMessage({ type: "release", entries });
}

function saved(path) {
  return caches.match(path, { cacheName: CACHE, ignoreVary: true });
}

/** The server first, so an update shows at once. The saved copy when it is away or very slow. */
async function fresh(request, path) {
  const answer = fetch(request);
  const late = new Promise((resolve) => setTimeout(resolve, PATIENCE));
  try {
    const response = await Promise.race([answer, late]);
    if (response && response.status < 500) return response;
  } catch {
    // Offline: the saved copy below.
  }
  return (await saved(path)) ?? answer;
}

async function file(request) {
  const match = await caches.match(request, { ignoreVary: true });
  if (match) return match;
  const response = await fetch(request);
  // A missing file can be answered with the page.
  if (response.status === 200 && !response.headers.get("Content-Type")?.startsWith("text/html")) {
    const cache = await caches.open(CACHE);
    await cache.put(request, response.clone()).catch(() => undefined);
  }
  return response;
}

self.addEventListener("install", (event) => event.waitUntil(install()));
self.addEventListener("activate", (event) => event.waitUntil(activate()));
self.addEventListener("fetch", (event) => {
  const { request } = event;
  const { origin, pathname } = new URL(request.url);
  if (request.method !== "GET" || origin !== self.location.origin) return;
  if (request.headers.has("Range")) return;
  if (serverPaths.some((path) => pathname === path || pathname.startsWith(`${path}/`))) return;

  if (request.destination === "document") event.respondWith(fresh(request, PAGE));
  else if (publicFiles.includes(pathname)) event.respondWith(fresh(request, pathname));
  else if (pathname.startsWith("/static/")) event.respondWith(file(request));
});
