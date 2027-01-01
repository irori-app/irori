// Learn from genres, damping the impact of one heavily played game.
// Keep the best copy of each title. No profile or activity leaves the hook.
function genres(game) {
  return new Set(game.genres.map(g => g.trim().toLowerCase()).filter(Boolean));
}
irori.registerHook("collection.filter", ({ games }) => {
  const weights = new Map(), played = new Set();
  const title = g => g.title.trim().toLowerCase();
  for (const g of games) {
    if (!g.playtime_mins) continue;
    played.add(title(g));
    const kinds = genres(g);
    if (!kinds.size) continue;
    const share = Math.log2(1 + g.playtime_mins) / kinds.size;
    for (const kind of kinds) weights.set(kind, (weights.get(kind) || 0) + share);
  }

  const picks = new Map();
  for (const g of games) {
    if (g.playtime_mins || (irori.settings.installed_only && !g.is_installed)) continue;
    const name = title(g);
    if (!name || played.has(name)) continue;
    let score = 0;
    for (const kind of genres(g)) score += weights.get(kind) || 0;
    if (!score) continue;
    const old = picks.get(name);
    if (!old || (g.is_installed !== old.game.is_installed ? g.is_installed : score > old.score)) {
      picks.set(name, { game: g, score });
    }
  }
  const sorted = [...picks.values()].sort((a, b) =>
    b.score - a.score || Number(b.game.is_installed) - Number(a.game.is_installed));
  const pt = irori.settings.language === "pt_BR";
  return [{ id: "matches", name: pt ? "Novidades nos seus gêneros mais jogados" : "Unplayed picks by genre",
    ranked: true, game_keys: sorted.slice(0, irori.settings.limit || 12).map(p => p.game.key) }];
});
