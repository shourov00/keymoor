// Shows messages about servers while the app is closed. It keeps no copy of the app.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("push", (e) => {
  let m = {};
  try {
    m = e.data.json();
  } catch {}
  const tag = m.monitor == null ? "test" : `monitor-${m.monitor}`;
  e.waitUntil(self.registration.showNotification(m.title || "News about your servers", {
    body: m.text || "", tag, renotify: true, icon: "/icon-192.png", timestamp: (m.at || Date.now() / 1000) * 1000, requireInteraction: m.tone === "down", data: { monitor: m.monitor ?? null },
  }));
});
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const monitor = e.notification.data?.monitor ?? null;
  e.waitUntil((async () => {
    const open = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    // An open app is only told where to go, so its terminals stay.
    if (open[0]) return open[0].postMessage({ monitor }), open[0].focus();
    return self.clients.openWindow("/#monitor" + (monitor === null ? "" : `=${monitor}`));
  })());
});
