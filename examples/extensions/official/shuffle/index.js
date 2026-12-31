// A uniform draw over visible entries. Read at most two rows per click,
// even if the library spans hundreds of pages.
const pt = irori.settings.language === "pt_BR";
function panel(items = []) {
  return { type: "card", title: pt ? "O que jogar?" : "What should I play?", children: [
    ...items,
    { type: "button", label: pt ? "Sortear jogo" : "Pick a game", action_id: "refresh" }
  ] };
}
irori.registerHook("ui.slot", () => panel());
irori.registerHook("ui.action", async ({ action_id }) => {
  if (action_id !== "refresh") return null;
  try {
    const first = await irori.callHost("host.library.list", { limit: 1 });
    if (!first.total) return { node: panel([{ type: "text", text: pt ? "Biblioteca vazia." : "Empty library." }]) };
    if (first.total > 1000001) return { notice: pt ? "Biblioteca grande demais para o sorteio." : "Library exceeds the draw limit." };
    const offset = Math.floor(Math.random() * first.total);
    const page = offset ? await irori.callHost("host.library.list", { offset, limit: 1 }) : first;
    const game = page.items[0];
    if (!game || page.total !== first.total) return { notice: pt ? "A biblioteca mudou. Tente de novo." : "Library changed. Try again." };
    const title = game.title || game.app_name;
    const status = game.is_installed ? (pt ? "Instalado" : "Installed") : (pt ? "Não instalado" : "Not installed");
    return { notice: Array.from(title).slice(0, 100).join(""), node: panel([
      { type: "heading", text: title },
      { type: "text", text: game.runner + " · " + status + " · " + game.playtime_mins + " min", muted: true }
    ]) };
  } catch {
    return { notice: pt ? "Não foi possível consultar a biblioteca." : "Library unavailable." };
  }
});
