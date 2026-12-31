// Online multiplayer and generic co-op do not guarantee a shared screen.
const local = new Set([
  "local multiplayer", "local co op", "local coop", "couch co op", "couch coop",
  "shared split screen co op", "shared split screen pvp", "shared split screen",
  "local pvp", "local versus", "multijogador local", "multiplayer local",
  "cooperativo local", "coop local", "co op local", "jogador contra jogador local",
  "tela compartilhada dividida", "tela compartilhada", "tela dividida", "split screen",
  "shared screen", "pvp local", "multijoueur local", "coopération locale",
  "multijugador local", "cooperativo en local"
]);
function matches(label) {
  return local.has(label.trim().toLowerCase().replace(/[-‐‑/\s]+/g, " "));
}
irori.registerHook("collection.filter", ({ games }) => {
  const ready = [], later = [];
  for (const game of games) {
    if (!game.is_installed && irori.settings.installed_only) continue;
    if (game.tags.some(matches) || game.genres.some(matches)) {
      (game.is_installed ? ready : later).push(game.key);
    }
  }
  return [{ id: "local", name: irori.settings.language === "pt_BR" ? "Para jogar no sofá" : "Couch multiplayer",
    ranked: true, game_keys: ready.concat(later) }];
});
