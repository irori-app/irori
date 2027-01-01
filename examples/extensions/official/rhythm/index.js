// Estimate whether a natural play session fits the configured time budget.
const pt = irori.settings?.language === "pt_BR";
const minutes = irori.settings?.minutes || 30;
const inspect = { type: "button", action_id: "refresh", label: pt ? "Ver ritmo" : "Check pace" };
const panel = children => ({ type: "card", title: pt ? "Ritmo de jogo" : "Play rhythm", children });

irori.registerHook("ui.slot", () => panel([inspect]));
irori.registerHook("ui.action", async ({ game, action_id }) => {
  if (action_id !== "refresh" || !game) return null;
  try {
    const key = game.runner + ":" + game.app_name;
    const { items } = await irori.callHost("host.sessions.list", { key, limit: 30 });
    const tracked = items.filter(s => !s.manual);
    const completed = tracked.filter(s => !s.crashed && s.seconds > 0).map(s => s.seconds);
    const failures = tracked.filter(s => s.crashed).length;
    const itemsLabel = pt ? "Sessões recentes" : "Recent sessions";
    const summary = { type: "stat_grid", columns: 2, items: [
      { label: itemsLabel, value: String(items.length) },
      { label: pt ? "Falhas" : "Crashes", value: String(failures), tone: failures ? "warning" : "default" }
    ] };
    if (!completed.length) return { node: panel([summary,
      { type: "text", text: pt ? "Sem sessões automáticas concluídas." : "No completed tracked sessions." }
    ]) };
    const fit = completed.filter(s => s <= minutes * 60).length;
    const lengths = completed.slice().sort((a, b) => a - b);
    const n = completed.length;
    const median = (lengths[Math.floor(n / 2)] + lengths[Math.floor((n - 1) / 2)]) / 2;
    return { node: panel([
      summary,
      { type: "metric", label: pt ? "Duração mediana" : "Median length",
        value: median < 60 ? median + " s" : Math.round(median / 6) / 10 + " min" },
      { type: "sparkline", label: pt ? "Duração em minutos" : "Session minutes",
        values: completed.reverse().map(s => s / 60) },
      { type: "progress", value: fit / n, label: fit + " / " + n + (pt ? " em até " : " within ") + minutes + " min" },
      { type: "text", muted: true, text: pt ? "O cálculo exclui falhas e registros manuais." : "Excludes crashes and manual entries." }
    ]) };
  } catch {
    return { notice: pt ? "Não foi possível ler as sessões." : "Could not read sessions." };
  }
});
