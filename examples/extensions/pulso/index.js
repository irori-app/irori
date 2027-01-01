// Count real games. The small chart uses sample data, not personal history.
irori.registerHook("collection.filter", async ({ games }) => {
  const played = games.filter(game => game.playtime_mins > 0);
  return {
    collections: [{
      id: "weekly",
      name: "Pulso",
      game_keys: played.map(game => game.key),
      metric: played.length,
      caption: "Games played",
      series: [1, 4, 3, 7, 2, 6, 5]
    }]
  };
});
