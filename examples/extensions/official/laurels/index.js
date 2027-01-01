// The host exposes local history only. No inference about remote completion.
const pt = irori.settings?.language === "pt_BR";
const pageSize = 5;
const card = children => ({ type: "card", title: pt ? "Conquistas locais" : "Local unlocks", children });
const button = (label, action_id) => ({ type: "button", action_id, label });
const open = button(pt ? "Ver conquistas" : "View unlocks", "refresh");

function detail(unlock) {
  const at = Date.parse(unlock.at);
  const date = Number.isFinite(at) ? new Date(at).toISOString().slice(0, 10) + " UTC" : "?";
  const name = unlock.name || (pt ? "Sem nome" : "Untitled");
  return { type: "metric", label: name, value: date };
}

irori.registerHook("ui.slot", () => card([open]));
irori.registerHook("ui.action", async ({ action_id, game }) => {
  const page = /^offset-([1-9]\d{0,6})$/.exec(action_id);
  if (!game || (!page && action_id !== "refresh")) return null;
  const offset = page ? Number(page[1]) : 0;
  if (offset > 1000000 || offset % pageSize) return null;
  try {
    const key = game.runner + ":" + game.app_name;
    const { items, total } = await irori.callHost("host.achievements.list", { key, limit: pageSize, offset });
    if (!items.length) return { node: card([
      { type: "text", text: pt ? "Nenhuma conquista nesta página." : "No unlocks on this page." }, open
    ]) };
    const next = offset + pageSize;
    const nav = [];
    if (offset) nav.push(button(pt ? "Voltar" : "Back", offset === pageSize ? "refresh" : "offset-" + (offset - pageSize)));
    if (next < total && next <= 1000000) nav.push(button(pt ? "Avançar" : "Next", "offset-" + next));
    return { node: card([
      { type: "text", muted: true, text: (offset + 1) + "–" + (offset + items.length) + " / " + total },
      ...items.map(detail),
      ...(nav.length ? [{ type: "row", children: nav }] : [])
    ]) };
  } catch {
    return { notice: pt ? "Histórico de conquistas indisponível." : "Unlock history unavailable." };
  }
});
