const design = recipe.design;
function choose(games) {
  const items = games.filter(g => {
    const rules = [];
    if (recipe.installed) rules.push(g.is_installed);
    if (recipe.unplayed) rules.push(g.playtime_mins === 0);
    if (design.time === "short") rules.push(g.playtime_mins > 0 && g.playtime_mins < 60);
    if (design.time === "long") rules.push(g.playtime_mins >= 60);
    return !rules.length || (design.any ? rules.some(Boolean) : rules.every(Boolean));
  });
  if (design.most_played) items.sort((a,b) => b.playtime_mins - a.playtime_mins);
  else if (recipe.alphabetical) items.sort((a,b) => a.title < b.title ? -1 : a.title > b.title ? 1 : 0);
  return items;
}
function plot(items) {
  if (design.chart === "off") return {};
  const hours = design.chart === "hours";
  const series = hours ? [0,0,0,0] : [0,0];
  for (const game of items) {
    const m = game.playtime_mins;
    const bin = hours ? (m === 0 ? 0 : m < 60 ? 1 : m < 300 ? 2 : 3) : Number(!game.is_installed);
    series[bin] = Math.min(65535, series[bin]+1);
  }
  return {series,caption:hours ? "0 · <1h · 1–5h · 5h+" : "✓ · ×"};
}
irori.registerHook("collection.filter", ({games}) => {
  const items = choose(games);
  return [{id:"selection",name:recipe.title,public:recipe.public,ranked:true,
    game_keys:items.map(g => g.key),metric:items.length,...plot(items),
    ...(recipe.public ? {value:items.length,values:Object.fromEntries(items.slice(0,1024).map(g => [g.key,recipe.title]))} : {})}];
});
