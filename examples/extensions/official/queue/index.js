// No automatic changes. Operations are directional, never a blind toggle.
// The host independently denies unsafe or private queues.
const pt = irori.settings?.language === "pt_BR";
const panel = children => ({ type: "card", title: pt ? "Fila de jogos" : "Game queue", children });
const refresh = { type: "button", label: pt ? "Atualizar" : "Refresh", action_id: "refresh" };

function control(paused) {
  return paused
    ? { type: "button", action_id: "resume", label: pt ? "Retomar fila inteira" : "Resume entire queue" }
    : { type: "button", action_id: "pause", label: pt ? "Pausar fila inteira" : "Pause entire queue" };
}

function describe({ items, paused, truncated }) {
  if (!items.length) return panel([{ type: "text", text: pt ? "Fila visível vazia." : "No visible downloads." }, refresh]);
  const count = state => String(items.filter(item => item.state === state).length);
  const children = [
    { type: "badge", tone: paused ? "warning" : "info",
      label: paused ? (pt ? "Fila pausada" : "Queue paused") : (pt ? "Fila ativa" : "Queue active") },
    { type: "stat_grid", columns: 3, items: [
      { label: pt ? "Em curso" : "Running", value: count("running") },
      { label: pt ? "Na fila" : "Waiting", value: count("queued") },
      { label: pt ? "Em pausa" : "Paused", value: count("paused") }
    ] }
  ];
  if (truncated) children.push({ type: "text", text: pt ? "Mostrando só os 100 primeiros." : "Showing the first 100 only." });
  else children.push(control(paused));
  children.push(refresh);
  return panel(children);
}

async function view() {
  try {
    return describe(await irori.callHost("host.downloads.list", {}));
  } catch {
    return panel([{ type: "text", text: pt ? "Fila indisponível." : "Queue unavailable." }, refresh]);
  }
}

irori.registerHook("ui.slot", view);
irori.registerHook("ui.action", async ({ slot, action_id }) => {
  if (slot !== "sidebar_page") return null;
  if (action_id === "refresh") return { node: await view() };
  if (action_id !== "pause" && action_id !== "resume") return null;
  try {
    const current = await irori.callHost("host.downloads.list", {});
    const pause = action_id === "pause";
    if (!current.items.length || current.truncated || current.paused === pause) {
      return { node: describe(current), notice: pt ? "A fila mudou. Confira o estado." : "Queue changed. Check its status." };
    }
    const result = pause
      ? await irori.callHost("host.downloads.pause", {})
      : await irori.callHost("host.downloads.resume", {});
    const label = result.paused ? (pt ? "Fila pausada." : "Queue paused.") : (pt ? "Fila retomada." : "Queue resumed.");
    // Individual items may still be transitioning. Keep reversal one click away.
    return { notice: label, node: panel([{ type: "text", text: label }, control(result.paused), refresh]) };
  } catch {
    return { notice: pt ? "Confira as permissões, a conexão e a fila." : "Check permissions, connectivity and the queue." };
  }
});
