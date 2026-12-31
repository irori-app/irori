// All counts come from the current library. No invented dates or activity.
irori.registerHook("collection.filter", ({ games }) => {
  const played = games.filter(g => g.playtime_mins > 0);
  const series = [0, 0, 0, 0];
  for (const game of played) {
    const mins = game.playtime_mins;
    series[mins < 60 ? 0 : mins < 300 ? 1 : mins < 1200 ? 2 : 3]++;
  }
  played.sort((a, b) => b.playtime_mins - a.playtime_mins);
  return [{
    id: "played", name: "Games played", ranked: true, public: true,
    game_keys: played.map(g => g.key), metric: played.length,
    caption: "Hours per game · <1 / 1–5 / 5–20 / 20+", series
  }];
});
const explain = "Each bar counts games in a playtime range. Games with no play time are excluded.";
irori.registerHook("ui.slot", () => ({
  type: "card", title: "Your playtime", children: [
    { type: "summary", source: "irori.pulse", collection: "played" },
    { type: "grid", columns: 3, children: [0,1,2].map(index =>
      ({ type: "cover", collection: "played", index })) },
    { type: "guide", label: "Read the chart", action_id: "explain",
      steps: [explain, "Open the command palette and choose Games played to see your most played titles first. Choose it again to undo."] }
  ]
}));
irori.registerHook("ui.action", ({ action_id }) =>
  action_id === "explain" ? { notice: explain } : null);
