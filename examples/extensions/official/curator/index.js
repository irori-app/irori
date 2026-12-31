// These three queues never overlap. Review the game in Irori before editing.
irori.registerHook("collection.filter", ({ games }) => {
  const pt = irori.settings.language === "pt_BR";
  const empty = [], genres = [], tags = [];
  for (const game of games) {
    const hasGenre = game.genres.some(g => g.trim());
    const hasTag = game.tags.some(t => t.trim());
    if (!hasGenre && !hasTag) empty.push(game.key);
    else if (!hasGenre) genres.push(game.key);
    else if (!hasTag) tags.push(game.key);
  }
  return [
    { id: "empty", name: pt ? "Sem gêneros nem etiquetas" : "No genres or tags", game_keys: empty },
    { id: "genres", name: pt ? "Faltam gêneros" : "Missing genres only", game_keys: genres },
    { id: "tags", name: pt ? "Faltam etiquetas" : "Missing tags only", game_keys: tags }
  ];
});
