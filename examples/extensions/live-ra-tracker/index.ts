/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Live RA Tracker: defines a full achievement set on launch (`set_set`),
// pushes live in-game unlocks during `background.playing` (`update_live`),
// publishes `ra_progress` to PublishedDataStore for Game Page `game_fields`
// + Theme Studio v2, and renders both `game_page_section` and `slot:bp_overlay`.

interface RaProgress {
  unlocked: number;
  total: number;
  hardcore: boolean;
}

const DEFAULT_SET = [
  { id: "ra-first-step", name: "First Steps", description: "Start your session", unlocked: true },
  { id: "ra-boss-1", name: "First Trial", description: "Clear the opening trial", unlocked: false },
  { id: "ra-mastery", name: "True Mastery", description: "Complete every challenge", unlocked: false },
];

function summarize(title: string, state: RaProgress): { type: string; title: string; children: unknown[] } {
  const ratio = state.total > 0 ? state.unlocked / state.total : 0;
  return {
    type: "card",
    title: `RA Tracker · ${title}`,
    children: [
      { type: "badge", label: state.hardcore ? "Hardcore" : "Softcore", tone: state.hardcore ? "accent" : "info" },
      { type: "progress", label: `${state.unlocked}/${state.total} achievements`, value: Math.min(1, Math.max(0, ratio)) },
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
    const existing = await irori.callHost("host.achievements.get_set", { key: payload.key });
    let unlocked = existing.items.filter((a) => Boolean(a.unlocked)).length;
    if (existing.items.length === 0) {
      await irori.callHost("host.achievements.set_set", { key: payload.key, achievements: DEFAULT_SET });
      unlocked = 1;
    }
    await irori.callHost("host.data.set_game", {
      key: "ra_progress",
      game_key: payload.key,
      value: `${unlocked}/${Math.max(existing.items.length, DEFAULT_SET.length)}`,
    });
  } catch {
    // Offline or permission-denied scenarios degrade cleanly without crashing.
  }
  return null;
});

irori.registerHook("background.playing", async (payload: { key?: string; running?: string[] }) => {
  const key = payload.key ?? payload.running?.[0];
  if (!key) return null;
  try {
    const res = await irori.callHost("host.achievements.update_live", {
      key,
      updates: [{ id: "ra-boss-1", unlocked: true, unlocked_at: new Date().toISOString() }],
    });
    await irori.callHost("host.data.set_game", {
      key: "ra_progress",
      game_key: key,
      value: `${Math.min(DEFAULT_SET.length, 1 + res.updated)}/${DEFAULT_SET.length}`,
    });
  } catch {
    // Degrade gracefully when live achievements are unavailable.
  }
  return null;
});

irori.registerHook("ui.slot", async (payload: { slot: string; title?: string; runner?: string; app_name?: string }) => {
  const hardcore = Boolean(irori.settings?.hardcore ?? true);
  let unlocked = 1;
  let total = DEFAULT_SET.length;
  if (payload.runner && payload.app_name) {
    try {
      const set = await irori.callHost("host.achievements.get_set", { key: `${payload.runner}:${payload.app_name}` });
      if (set.items.length > 0) {
        total = set.items.length;
        unlocked = set.items.filter((a) => Boolean(a.unlocked)).length;
      }
    } catch {
      unlocked = 0;
    }
  }
  return summarize(payload.title ?? "Active Game", { unlocked, total, hardcore });
});

irori.registerHook("ui.surface", async (payload: { title?: string }) => ({
  version: 1,
  surface: {
    kind: "widget",
    body: [
      { type: "stat", label: payload.title ?? "Active Game", value: "1/3", detail: "Hardcore RA", tone: "accent" },
      { type: "progress", label: "Mastery", value: 0.33 },
    ],
  },
}));
