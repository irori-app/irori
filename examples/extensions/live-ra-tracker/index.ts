/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Live RA Tracker: imports achievements on launch, publishes per-game progress
// via host.data.set_game for Game Page + Theme v2, and renders both ui.slot
// and unified ui.surface cards (Game Page + Big Screen Quick Access).

interface RaProgress {
  unlocked: number;
  total: number;
  hardcore: boolean;
}

function summarize(title: string, state: RaProgress): { type: string; title: string; children: unknown[] } {
  const ratio = state.total > 0 ? state.unlocked / state.total : 0;
  return {
    type: "card",
    title: `RA Tracker · ${title}`,
    children: [
      {
        type: "badge",
        label: state.hardcore ? "Hardcore" : "Softcore",
        tone: state.hardcore ? "accent" : "info",
      },
      {
        type: "progress",
        label: `${state.unlocked}/${state.total} achievements`,
        value: Math.min(1, Math.max(0, ratio)),
      },
      {
        type: "stat_grid",
        columns: 2,
        items: [
          { label: "Unlocked", value: String(state.unlocked), tone: "success" },
          { label: "Remaining", value: String(Math.max(0, state.total - state.unlocked)) },
        ],
      },
    ],
  };
}

irori.registerHook("game.started", async (payload: { key: string; runner: string; app_name: string }) => {
  try {
    const existing = await irori.callHost("host.achievements.list", { key: payload.key, limit: 20 });
    let unlocked = existing.total;
    if (unlocked === 0) {
      await irori.callHost("host.achievements.import", {
        key: payload.key,
        unlocks: [{ id: "ra-first-step", name: "First Steps", at: new Date().toISOString() }],
      });
      unlocked = 1;
    }
    await irori.callHost("host.data.set_game", {
      key: "ra_progress",
      game_key: payload.key,
      value: `${unlocked}/10`,
    });
  } catch {
    // Offline or permission-denied scenarios degrade cleanly without crashing.
  }
  return null;
});

irori.registerHook("ui.slot", async (payload: { slot: string; title?: string; runner?: string; app_name?: string }) => {
  const hardcore = Boolean(irori.settings?.hardcore ?? true);
  let unlocked = 1;
  if (payload.runner && payload.app_name) {
    try {
      const list = await irori.callHost("host.achievements.list", {
        key: `${payload.runner}:${payload.app_name}`,
        limit: 50,
      });
      unlocked = list.total;
    } catch {
      unlocked = 0;
    }
  }
  return summarize(payload.title ?? "Active Game", { unlocked, total: 10, hardcore });
});

irori.registerHook("ui.surface", async (payload: { title?: string }) => ({
  version: 1,
  surface: {
    kind: "widget",
    body: [
      { type: "stat", label: payload.title ?? "Active Game", value: "1/10", detail: "Hardcore RA", tone: "accent" },
      { type: "progress", label: "Mastery", value: 0.1 },
    ],
  },
}));
