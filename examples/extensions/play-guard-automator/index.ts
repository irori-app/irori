/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Play Guard Automator: pauses active downloads while a game runs (`own_pause`),
// optionally vetoes launch via `launch.before` (`{ cancel: true, reason }`),
// publishes `guard_active` to PublishedDataStore for Theme v2 bindings, and
// writes periodic session summaries via `background.every`.

let pausedByGuard = false;

irori.registerHook("launch.before", async (payload: { title: string; sandboxed: boolean }) => {
  const autoPause = Boolean(irori.settings?.pause_downloads ?? true);
  const vetoDownloading = Boolean(irori.settings?.veto_when_downloading ?? false);
  if (vetoDownloading) {
    try {
      const queue = await irori.callHost("host.downloads.list", {});
      if (!queue.paused && queue.items.some((i) => i.state === "running")) {
        return {
          cancel: true,
          reason: `Play Guard blocked ${payload.title} while downloads are active`,
        };
      }
    } catch {
      // Fail-open when download queue cannot be queried.
    }
  }
  return {
    notice_message: autoPause
      ? `Play Guard active for ${payload.title}: downloads pause during play`
      : `Play Guard monitoring ${payload.title}`,
  };
});

irori.registerHook("game.started", async () => {
  if (!(irori.settings?.pause_downloads ?? true)) return null;
  try {
    const queue = await irori.callHost("host.downloads.list", {});
    if (!queue.paused && queue.items.length > 0) {
      const res = await irori.callHost("host.downloads.pause", {});
      if (res.changed) pausedByGuard = true;
    }
    await irori.callHost("host.data.set", { key: "guard_active", value: pausedByGuard });
  } catch {
    // Graceful no-op when downloads are unavailable or denied.
  }
  return null;
});

irori.registerHook("game.exited", async () => {
  if (!pausedByGuard) return null;
  try {
    await irori.callHost("host.downloads.resume", {});
    pausedByGuard = false;
    await irori.callHost("host.data.set", { key: "guard_active", value: false });
  } catch {
    // Leave flag unchanged so retry or host auto-resume handles it.
  }
  return null;
});

irori.registerHook("background.tick", async () => {
  try {
    const queue = await irori.callHost("host.downloads.list", {});
    await irori.callHost("host.kv.set", {
      key: "last_check",
      value: JSON.stringify({ at: new Date().toISOString(), queued: queue.items.length, pausedByGuard }),
    });
  } catch {
    // Offline fallback.
  }
  return null;
});
