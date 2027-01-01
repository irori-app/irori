// Compare titles conservatively. Preserve edition names, numbers and punctuation.
// Never merge records or assume that a shared title proves equivalence.
irori.registerHook("collection.filter", ({ games }) => {
  const groups = new Map();
  for (const game of games) {
    const name = game.title.toLowerCase().replace(/[®™©]/g, "").trim().replace(/\s+/g, " ");
    if (!name) continue;
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push(game);
  }

  const installed = [], others = [];
  for (const group of groups.values()) {
    if (group.length < 2 || group.every(g => g.runner === group[0].runner)) continue;
    const ready = group.filter(g => g.is_installed);
    const double = ready.some(g => g.runner !== ready[0].runner);
    const keys = double ? installed : others;
    for (const g of ready) keys.push(g.key);
    for (const g of group) if (!g.is_installed) keys.push(g.key);
  }

  const pt = irori.settings.language === "pt_BR";
  return [
    { id: "multiple", name: pt ? "Mesmo título instalado em várias lojas" : "Matching titles installed from multiple stores",
      ranked: true, game_keys: installed },
    { id: "matches", name: pt ? "Outros títulos iguais entre lojas" : "Other title matches across stores",
      ranked: true, game_keys: others }
  ];
});
