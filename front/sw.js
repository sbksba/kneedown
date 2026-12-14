// Kneedown service worker: makes the web-app installable and usable offline.
//
// - The app itself (page, wasm, scripts, styles, fonts, icons) is cached and
//   served from the cache when offline; pages always try the network first,
//   so a new version shows up as soon as the server is reachable.
// - Read-only API answers (seasons, sessions, laps, circuits) are kept as a
//   fallback for offline reading. Live data, pit rooms and pit boards are
//   never cached: they only make sense live.
// - Requests to another origin (a server set for a native shell) go straight
//   to the network.
// The app registers this worker as /sw.js?v=<version> (APP_VERSION in
// front/src/main.rs, from Cargo.toml): each release gets its own cache, and
// the old one is dropped when the new worker takes over.
const VERSION = new URL(self.location).searchParams.get("v") || "dev";
const CACHE = "kneedown-" + VERSION;
const SHELL = ["/", "/manifest.webmanifest", "/favicon.svg", "/icons/icon-192.png", "/icons/icon-512.png"];
const LIVE = /^\/api\/(live|pit|board)(\/|$)|\/stream$/;

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE);
      await cache.addAll(SHELL);
      // The page names its hashed scripts, wasm and styles: cache them too.
      const html = await (await fetch("/", { cache: "no-store" })).text();
      const assets = [...html.matchAll(/(?:href|src)="(\/[^"]+\.(?:js|wasm|css))"/g)].map((m) => m[1]);
      await cache.addAll([...new Set(assets)]);
      await self.skipWaiting();
    })(),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const key of await caches.keys()) if (key !== CACHE) await caches.delete(key);
      await self.clients.claim();
    })(),
  );
});

async function networkFirst(request, fallbackUrl) {
  const cache = await caches.open(CACHE);
  try {
    const response = await fetch(request);
    if (response.ok) cache.put(fallbackUrl || request, response.clone());
    return response;
  } catch (e) {
    const cached = await cache.match(fallbackUrl || request);
    if (cached) return cached;
    throw e;
  }
}

async function cacheFirst(request) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request);
  if (cached) return cached;
  const response = await fetch(request);
  if (response.ok) cache.put(request, response.clone());
  return response;
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (url.pathname.startsWith("/api/")) {
    if (!LIVE.test(url.pathname)) event.respondWith(networkFirst(request));
    return;
  }
  if (request.mode === "navigate") {
    // every page of the app is the same document: fall back on "/"
    event.respondWith(networkFirst(request, "/"));
    return;
  }
  event.respondWith(cacheFirst(request));
});
