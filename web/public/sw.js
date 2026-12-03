// The passthrough service worker: it exists so the browser may offer the
// console as an installed app. It caches NOTHING — the console is live
// (one fetch primes, /ws keeps it true) and a cache would lie about the
// fleet. Every request goes to the network, byte for byte.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => e.respondWith(fetch(e.request)));
