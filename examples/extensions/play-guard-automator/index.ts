/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Play Guard Automator: pauses active downloads while a game runs, publishes
// guard_active via host.data.set for Theme v2 bindings, and resumes cleanly on exit.

let pausedByGuard = false;

irori.registerHook("launch.before", async (payload: { title: string; sandboxed: boolean }) => {
  const autoPause = Boolean(irori.settings?.pause_downloads ?? true);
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
