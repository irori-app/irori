// Match each timestamp to the most recent tracked session containing it.
// Manual entries may only have a month. Never attribute unlocks to them.
const pt = irori.settings?.language === "pt_BR";
const panel = children => ({ type: "card", title: pt ? "Sessões em destaque" : "Session highlights", children });
const text = (text, muted = false) => ({ type: "text", text, muted });

function matchSessions(sessions, unlocks) {
  const rows = sessions.filter(s => !s.manual && s.seconds > 0).map(s => {
    const start = Date.parse(s.started);
    return { start, end: start + s.seconds * 1000, names: [] };
  }).filter(s => Number.isFinite(s.start)).sort((a, b) => b.start - a.start);
  for (const unlock of unlocks) {
    const at = Date.parse(unlock.at);
    const session = rows.find(s => at >= s.start && at <= s.end);
    if (session) session.names.push(unlock.name || (pt ? "Sem nome" : "Untitled"));
  }
  return rows.filter(s => s.names.length).sort((a, b) => b.names.length - a.names.length || b.start - a.start);
}

irori.registerHook("ui.slot", () => panel([
  { type: "button", label: pt ? "Rever destaques" : "Find highlights", action_id: "refresh" }
]));
irori.registerHook("ui.action", async ({ game, action_id }) => {
  if (!game || action_id !== "refresh") return null;
  try {
    const key = game.runner + ":" + game.app_name;
    const sessions = await irori.callHost("host.sessions.list", { key, limit: 30 });
    if (!sessions.items.some(s => !s.manual && s.seconds > 0)) {
      return { node: panel([text(pt ? "Sem sessões automáticas recentes." : "No recent tracked sessions.")]) };
    }
    const unlocks = await irori.callHost("host.achievements.list", { key, limit: 100 });
    const matches = matchSessions(sessions.items, unlocks.items);
    const children = [text(pt ? "Até 30 sessões e 100 conquistas recentes." : "Up to 30 recent sessions and 100 recent unlocks.", true)];
    if (!matches.length) children.push(text(pt ? "Nenhuma conquista coincide com essas sessões." : "No unlocks match these sessions."));
    for (const row of matches.slice(0, 3)) {
      const stamp = new Date(row.start).toISOString().slice(0, 16).replace("T", " ");
      const count = row.names.length;
      children.push({ type: "metric", label: stamp + " UTC", value: String(count) });
      children.push(text(row.names.slice(0, 2).join(" · ") + (count > 2 ? " +" + (count - 2) : "")));
    }
    return { node: panel(children) };
  } catch {
    return { notice: pt ? "Confira o acesso às sessões e conquistas." : "Check access to sessions and unlocks." };
  }
});
