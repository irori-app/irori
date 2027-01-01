irori.registerHook("collection.filter", ({ games }) => {
  const short = games.filter(g => g.playtime_mins > 0 && g.playtime_mins < 60);
  short.sort((a, b) => b.playtime_mins - a.playtime_mins);
  return [{
    id: "short", name: "Under one hour", public: true, ranked: true,
    game_keys: short.map(g => g.key), value: short.length,
    ...(irori.capabilities?.().collectionValues ? {
      values: Object.fromEntries(short.slice(0, 1024).map(g => [g.key, g.playtime_mins + " min"]))
    } : {})
  }];
});
