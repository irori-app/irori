// Offline demo. Publish one bounded weekly series and the played collection.
irori.registerHook("collection.filter", async ({ games }) => ({
  collections: [{
    id: "weekly",
    name: "Pulso",
    game_keys: games.filter(g => g.playtime_mins > 0).map(g => g.key),
    series: [1, 4, 3, 7, 2, 6, 5]
  }]
}));
