/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// Smart Curator: builds ranked "Quick Sessions" and "Top Played" collections
// and renders both a sidebar slot and a unified ui.surface review page.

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
  return {
    collections: [
      {
        id: "quick-sessions",
        name: "Quick Sessions",
        game_keys: quick,
        ranked: true,
        public: true,
        metric: quick.length,
        caption: "Installed under 2h",
      },
      {
        id: "most-played",
        name: "Top Played",
        game_keys: favorites,
        ranked: true,
        public: true,
        metric: favorites.length,
        caption: "2h+ playtime",
      },
    ],
  };
});

irori.registerHook("ui.slot", async () => {
  let total = 0;
  try {
    const res = await irori.callHost("host.library.list", { limit: 50 });
    total = res.total;
  } catch {
    total = 0;
  }
  return {
    type: "column",
    children: [
      { type: "heading", text: "Smart Curator" },
      { type: "metric", label: "Visible library", value: `${total} games` },
      { type: "button", label: "Refresh curation", action_id: "refresh" },
    ],
  };
});

irori.registerHook("ui.surface", async () => ({
  version: 1,
  surface: {
    kind: "page",
    title: "Smart Curator",
    body: [
      { type: "banner", tone: "accent", text: "Preview proposed collection changes before applying." },
      { type: "diff", items: [{ label: "Quick Sessions", before: "0", after: "2" }] },
      { type: "button", label: "Apply batch", variant: "primary", action: "refresh" },
    ],
  },
}));

irori.registerHook("ui.action", async ({ action_id }: { action_id: string }) => ({
  notice: action_id === "refresh" ? "Smart Curator refreshed" : `Handled ${action_id}`,
}));
