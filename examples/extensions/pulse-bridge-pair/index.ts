/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Pulse Bridge Pair: publishes global + per-game metrics via host.data.* for
// Theme Studio v2 expressions (`ext.community.pulse-bridge-pair.momentum`),
// named slots (`slot:pulse_score`), and peer extension consumers.

interface PulseGame {
  key: string;
  title: string;
  playtime_mins: number;
  is_installed: boolean;
}

function pulseScore(playtimeMins: number): number {
  return Math.min(100, Math.round((playtimeMins / 300) * 100));
}

irori.registerHook("collection.filter", async ({ games }: { games: PulseGame[] }) => {
  const active = games.filter((g) => g.playtime_mins > 0);
  const values: Record<string, number> = {};
  for (const game of active) {
    values[game.key] = pulseScore(game.playtime_mins);
  }
  const avg = active.length > 0
    ? Math.round(Object.values(values).reduce((a, b) => a + b, 0) / active.length)
    : 0;
  try {
    await irori.callHost("host.data.set", { key: "momentum", value: avg });
    if (active.length > 0) {
      await irori.callHost("host.data.set_many", { key: "pulse_score", values });
    }
  } catch {
    // Offline/headless fallback when data store is inactive.
  }
  return {
    collections: [
      {
        id: "pulse-scored",
        name: "Pulse Scored",
        game_keys: active.map((g) => g.key),
        public: true,
        metric: active.length,
        caption: "Scored for v2 themes",
        values,
      },
    ],
  };
});

irori.registerHook("ui.slot", async (payload: { slot: string; title?: string }) => ({
  type: "card",
  title: `Pulse · ${payload.title ?? "Pulse Metrics"}`,
  children: [
    { type: "badge", label: "Theme v2 Bound", tone: "accent" },
    { type: "sparkline", values: [20, 35, 50, 68, 84], label: "Momentum" },
    { type: "button", label: "Sync score", action_id: "refresh" },
  ],
}));

irori.registerHook("ui.action", async () => ({
  notice: "Pulse metrics synchronized",
}));
