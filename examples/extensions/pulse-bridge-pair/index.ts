/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Pulse Bridge Pair: publishes per-game completion metrics for v2 Theme Studio
// expressions (`ext.community.pulse-bridge-pair.*`), named slots, and peer consumers.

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

irori.registerHook("ui.slot", async (payload: { slot: string; title?: string }) => {
  const title = payload.title ?? "Pulse Metrics";
  return {
    type: "card",
    title: `Pulse · ${title}`,
    children: [
      { type: "badge", label: "Theme v2 Bound", tone: "accent" },
      { type: "sparkline", values: [20, 35, 50, 68, 84], label: "Momentum" },
      { type: "button", label: "Sync score", action_id: "refresh" },
    ],
  };
});

irori.registerHook("ui.action", async () => ({
  notice: "Pulse metrics synchronized",
}));
