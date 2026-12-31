// Read only on request. Selecting a score changes only the current game's
// local rating. The launcher handles its normal persistence and refresh.
const pt = irori.settings.language === "pt_BR";
const label = pt ? "Minha nota" : "My rating";
function card(rating) {
  const children = [];
  if (rating === undefined) {
    children.push({ type: "button", label: pt ? "Ver nota" : "Show rating", action_id: "show" });
  } else {
    const value = rating ? rating + "/5" : (pt ? "Sem nota" : "Unrated");
    children.push({ type: "text", text: value });
    children.push({ type: "row", children: [1, 2, 3, 4, 5].map(n =>
      ({ type: "button", label: String(n), action_id: "rate" + n })) });
    if (rating) children.push({ type: "button", label: pt ? "Limpar nota" : "Clear rating", action_id: "rate0" });
  }
  return { type: "card", title: label, children };
}
irori.registerHook("ui.slot", () => card());
irori.registerHook("ui.action", async ({ action_id, game }) => {
  if (!game) return null;
  if (action_id === "refresh") return { node: card() };
  const key = game.runner + ":" + game.app_name;
  try {
    if (action_id === "show") {
      const { rating } = await irori.callHost("host.library.get", { key });
      return { node: card(rating), notice: label + " · " + (rating ? rating + "/5" : (pt ? "Sem nota" : "Unrated")) };
    }
    if (!/^rate[0-5]$/.test(action_id)) return null;
    const rating = Number(action_id.slice(-1));
    await irori.callHost("host.library.update", { key, rating });
    return { node: card(rating), notice: rating ? (pt ? "Nota salva." : "Rating saved.") :
      (pt ? "Nota removida." : "Rating cleared.") };
  } catch {
    return { notice: pt ? "Nota indisponível. Tente de novo." : "Rating unavailable. Try again." };
  }
});
