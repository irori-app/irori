// Read one short page after a click. A page number survives worker retirement.
const pt = irori.settings?.language === "pt_BR";
const pageSize = 5;
const button = (label, action_id) => ({ type: "button", label, action_id });
const card = children => ({ type: "card", title: pt ? "Diário de sessões" : "Session journal", children });
const open = button(pt ? "Ver sessões" : "View sessions", "refresh");

function duration(s) {
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  return [h && h + " h", m && m + " min", (s % 60 || !s) && s % 60 + " s"].filter(Boolean).join(" ");
}

function entry(row) {
  const stamp = Date.parse(row.started);
  const date = Number.isFinite(stamp) ? new Date(stamp).toISOString() : "";
  const flags = [];
  // A manual timestamp may represent an entire month. Omit its placeholder time.
  if (date) flags.push(row.manual ? row.started.slice(0, 10) : date.slice(0, 16).replace("T", " ") + " UTC");
  if (row.manual) flags.push(pt ? "Manual" : "Manual entry");
  if (row.crashed) flags.push(pt ? "Falha" : "Crash");
  return { type: "metric", label: flags.join(" · ") || "?", value: duration(row.seconds) };
}

irori.registerHook("ui.slot", () => card([open]));
irori.registerHook("ui.action", async ({ game, action_id }) => {
  const m = /^page-([1-9]\d{0,5})$/.exec(action_id);
  if (!game || (!m && action_id !== "refresh")) return null;
  const offset = m ? Number(m[1]) * pageSize : 0;
  if (offset > 1000000) return null;
  try {
    const key = game.runner + ":" + game.app_name;
    const { items, total } = await irori.callHost("host.sessions.list", { key, offset, limit: pageSize });
    if (!items.length) return { node: card([
      { type: "text", text: pt ? "Nenhuma sessão aqui." : "No sessions here." }, open
    ]) };
    const end = offset + items.length;
    const controls = [];
    if (offset) controls.push(button(pt ? "Mais recentes" : "Newer", offset === pageSize ? "refresh" : "page-" + (offset / pageSize - 1)));
    if (end < total && end <= 1000000) controls.push(button(pt ? "Anteriores" : "Older", "page-" + (offset / pageSize + 1)));
    return { node: card([
      { type: "text", muted: true, text: (offset + 1) + "–" + end + " / " + total },
      ...items.map(entry),
      { type: "metric", label: pt ? "Tempo nesta página" : "Time on this page",
        value: duration(items.reduce((sum, row) => sum + row.seconds, 0)) },
      ...(controls.length ? [{ type: "row", children: controls }] : [])
    ]) };
  } catch {
    return { notice: pt ? "Histórico indisponível. Confira o acesso." : "History unavailable. Check access." };
  }
});
