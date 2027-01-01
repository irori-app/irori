irori.registerHook("collection.filter", ({ games }) => {
  const fresh = games.filter(g => !g.playtime_mins);
  const ready = fresh.filter(g => g.is_installed).sort((a, b) => a.title.localeCompare(b.title));
  return [
    { id: "ready", name: "Installed and unplayed", ranked: true, public: true,
      metric: ready.length, caption: "Ready for a first session", game_keys: ready.map(g => g.key) },
    { id: "later", name: "Unplayed and not installed",
      game_keys: fresh.filter(g => !g.is_installed).map(g => g.key) }
  ];
});
irori.registerHook("ui.slot", () => ({
  type: "card", title: "What to play next", children: [
    { type: "summary", source: "irori.backlog", collection: "ready" },
    { type: "grid", columns: 3, children: [0,1,2].map(index =>
      ({ type: "cover", collection: "ready", index })) },
    { type: "text", text: "Choose Installed and unplayed in the palette to filter your library." },
    { type: "summary", source: "irori.pulse", collection: "played" },
    { type: "shortcut", source: "irori.pulse", command: "explain" }
  ]
}));
