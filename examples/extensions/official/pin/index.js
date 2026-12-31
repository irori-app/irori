// Keep the category name stable across languages. Only a user's explicit
// add/remove action can change membership. No category is ever deleted.
const category = "Irori Pin";
const pt = irori.settings.language === "pt_BR";
function panel(member) {
  const label = member ? (pt ? "Remover da lista" : "Remove from list") : (pt ? "Jogar depois" : "Play later");
  return { type: "card", title: category, children: [
    { type: "button", label, action_id: member ? "unpin" : "pin" }
  ] };
}
async function show(game) {
  try {
    const key = game.runner + ":" + game.app_name;
    const { items, total } = await irori.callHost("host.collections.list", { key, limit: 100 });
    const member = items.some(name => name.toLowerCase() === category.toLowerCase());
    if (member || total === items.length) return panel(member);
  } catch { /* Leave a retry control when the library is offline. */ }
  return { type: "card", title: category, children: [
    { type: "text", text: pt ? "Lista indisponível." : "List unavailable." },
    { type: "button", label: pt ? "Tentar de novo" : "Retry", action_id: "refresh" }
  ] };
}
irori.registerHook("ui.slot", show);
irori.registerHook("ui.action", async ({ action_id, game }) => {
  if (!game) return null;
  if (action_id === "refresh") return { node: await show(game) };
  if (action_id !== "pin" && action_id !== "unpin") return null;
  const member = action_id === "pin";
  const key = game.runner + ":" + game.app_name;
  try {
    const { changed } = await irori.callHost("host.collections.update", { key, category, member });
    const notice = member ? (pt ? "Adicionado ao Irori Pin." : "Added to Irori Pin.") :
      (pt ? "Removido do Irori Pin." : "Removed from Irori Pin.");
    return { node: panel(member), notice: changed ? notice : (pt ? "Lista já atualizada." : "List already up to date.") };
  } catch {
    return { notice: pt ? "Não foi possível atualizar o Irori Pin." : "Could not update Irori Pin." };
  }
});
