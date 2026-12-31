// The palette operates on the library snapshot. Exact progress is a separate
// on-demand lookup for a single visible game, never one request per tile.
const pt = irori.settings?.language === "pt_BR";
const hours = irori.settings?.hours || 10;
const goal = hours * 60;
const card = children => ({ type: "card", title: (pt ? "Meta de " : "Playtime goal · ") + hours + " h", children });
const format = minutes => Math.floor(minutes / 60) + " h " + minutes % 60 + " min";

irori.registerHook("collection.filter", ({ games }) => {
  const close = [];
  const reached = [];
  for (const game of games) {
    if (game.playtime_mins >= goal) reached.push(game.key);
    else if (game.playtime_mins >= goal * 0.8) close.push(game);
  }
  close.sort((a, b) => b.playtime_mins - a.playtime_mins);
  return [
    { id: "close", name: (pt ? "Perto da meta de " : "Close to ") + hours + " h",
      game_keys: close.map(g => g.key), ranked: true },
    { id: "reached", name: (pt ? "Meta atingida · " : "Goal reached · ") + hours + " h", game_keys: reached }
  ];
});

const overview = () => card([
  { type: "button", label: pt ? "Ver progresso" : "Check progress", action_id: "progress" }
]);
irori.registerHook("ui.slot", overview);
irori.registerHook("ui.action", async ({ game, action_id }) => {
  if (!game) return null;
  if (action_id === "refresh") return { node: overview() };
  if (action_id !== "progress") return null;
  try {
    const key = game.runner + ":" + game.app_name;
    const { playtime_mins: played } = await irori.callHost("host.library.get", { key });
    return { node: card([
      { type: "progress", label: format(played), value: Math.min(1, played / goal) },
      played >= goal
        ? { type: "badge", tone: "success", label: pt ? "Meta atingida" : "Goal reached" }
        : { type: "metric", label: pt ? "Falta jogar" : "Time left", value: format(goal - played) },
      { type: "button", label: pt ? "Voltar" : "Back", action_id: "refresh" }
    ]) };
  } catch {
    return { notice: pt ? "Tempo de jogo indisponível." : "Playtime unavailable." };
  }
});
