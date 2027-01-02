/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Smart Curator: publishes curated tiers & scores into PublishedDataStore for
// declarative Library filters/sorts, renders a multi-step wizard computing live
// diff previews from `host.library.query`, and executes `host.library.apply_batch`,
// `host.smart_categories.create`, and `host.library.undo`.

interface CuratedGame {
  key: string;
  title: string;
  playtime_mins: number;
  is_installed: boolean;
}

irori.registerHook("collection.filter", async ({ games }: { games: CuratedGame[] }) => {
  const quick = games.filter((g) => g.is_installed && g.playtime_mins < 120).map((g) => g.key);
  const favorites = games
    .filter((g) => g.playtime_mins >= 120)
    .sort((a, b) => b.playtime_mins - a.playtime_mins)
    .map((g) => g.key);
  const tiers: Record<string, string> = {};
  const scores: Record<string, number> = {};
  for (const g of games) {
    tiers[g.key] = g.playtime_mins >= 120 ? "core" : g.is_installed ? "quick" : "backlog";
    scores[g.key] = Math.min(100, Math.round(g.playtime_mins / 6) + (g.is_installed ? 20 : 0));
  }
  try {
    if (games.length > 0) {
      await irori.callHost("host.data.set_many", { key: "curated_tier", values: tiers, replace: true });
      await irori.callHost("host.data.set_many", { key: "curator_score", values: scores, replace: true });
    }
    await irori.callHost("host.data.publish_list", { key: "quick_sessions", items: quick });
  } catch {
    // Graceful offline/denied fallback.
  }
  return {
    collections: [
      { id: "quick-sessions", name: "Quick Sessions", game_keys: quick, ranked: true, public: true, metric: quick.length, caption: "Installed under 2h" },
      { id: "most-played", name: "Top Played", game_keys: favorites, ranked: true, public: true, metric: favorites.length, caption: "2h+ playtime" },
    ],
  };
});

irori.registerHook("ui.slot", async () => {
  let total = 0;
  try {
    const res = await irori.callHost("host.library.query", { limit: 50 });
    total = res.total;
  } catch {
    total = 0;
  }
  return {
    type: "column",
    children: [
      { type: "heading", text: "Smart Curator" },
      { type: "metric", label: "Visible library", value: `${total} games` },
      { type: "button", label: "Apply batch curation", action_id: "apply" },
      { type: "button", label: "Undo last batch", action_id: "undo" },
    ],
  };
});

irori.registerHook("ui.surface", async () => {
  let items: Array<{ label: string; before: string; after: string }> = [];
  try {
    const res = await irori.callHost("host.library.query", { limit: 20 });
    items = res.items.slice(0, 5).map((g) => ({
      label: g.title,
      before: g.playtime_mins >= 120 ? "unranked" : "backlog",
      after: g.playtime_mins >= 120 ? "core-favorite" : "quick-session",
    }));
  } catch {
    items = [];
  }
  return {
    version: 1,
    surface: {
      kind: "wizard",
      title: "Smart Curator Wizard",
      currentStep: 0,
      steps: [
        {
          id: "preview",
          title: "Preview library batch",
          body: [
            { type: "banner", tone: "accent", text: `Proposed updates for ${items.length} library games.` },
            items.length > 0
              ? { type: "diff", items }
              : { type: "empty", title: "No eligible games", detail: "Install or play games to curate." },
          ],
          footer: [
            { type: "button", label: "Apply batch", variant: "primary", action: "apply" },
            { type: "button", label: "Undo last", variant: "outline", action: "undo" },
          ],
        },
      ],
    },
  };
});

irori.registerHook("ui.action", async ({ action_id }: { action_id: string }) => {
  if (action_id === "undo") {
    try {
      const res = await irori.callHost("host.library.undo", {});
      return { notice: res.undone ? `Undid ${res.label ?? "batch"}` : "Nothing to undo" };
    } catch {
      return { notice: "Undo unavailable in offline mode" };
    }
  }
  if (action_id === "apply") {
    try {
      const res = await irori.callHost("host.library.query", { limit: 10 });
      const updates = res.items.map((g) => ({
        key: g.key,
        add_categories: [g.playtime_mins >= 120 ? "Top Played" : "Quick Sessions"],
      }));
      if (updates.length > 0) {
        await irori.callHost("host.library.apply_batch", { label: "Smart Curator batch", updates });
      }
      await irori.callHost("host.smart_categories.create", {
        name: "Quick Sessions (Auto)",
        rules: { installed: true, max_playtime_mins: 120 },
      });
      return { notice: `Curated ${updates.length} game(s) with undo snapshot` };
    } catch {
      return { notice: "Smart Curator batch skipped in offline mode" };
    }
  }
  return { notice: `Handled ${action_id}` };
});
