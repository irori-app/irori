/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Live RA Tracker: imports achievements on launch, tracks progress during play,
// and renders both a Game Page section and a Big Screen Quick Access overlay card.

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
    if (existing.total === 0) {
      await irori.callHost("host.achievements.import", {
        key: payload.key,
        unlocks: [
          { id: "ra-first-step", name: "First Steps", at: new Date().toISOString() },
        ],
      });
    }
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
  const title = payload.title ?? "Active Game";
  return summarize(title, { unlocked, total: 10, hardcore });
});
