irori.registerHook("collection.filter", ({ games }) => {
  const keys = games.filter(g => g.is_installed && !g.playtime_mins).map(g => g.key);
  return [{id: "first", name: "First session", game_keys: keys, metric: keys.length}];
});
irori.registerHook("ui.slot", () => ({
  type: "card", title: "Plan your next game", children: [
    {type: "summary", source: "example.shelf", collection: "first"},
    {type: "text", text: "Choose Review to add selected games to a local category."}
  ]
}));
