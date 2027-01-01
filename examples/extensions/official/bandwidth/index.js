// Total advertised payload, not remaining bytes. No polling or network probe.
const pt = irori.settings?.language === "pt_BR";
const speed = irori.settings?.mbps || 100;
const refresh = { type: "button", label: pt ? "Recalcular" : "Recalculate", action_id: "refresh" };
const panel = children => ({ type: "card", title: pt ? "Plano de download" : "Download planner", children: [...children, refresh] });

function size(bytes) {
  const unit = ["B", "KiB", "MiB", "GiB", "TiB"];
  let i = 0;
  while (bytes >= 1024 && i < unit.length - 1) { bytes /= 1024; i++; }
  return Number(bytes.toFixed(2)) + " " + unit[i];
}

function estimate(bytes) {
  const seconds = Math.ceil(bytes * 8 / (speed * 1000000));
  if (seconds < 60) return seconds + " s";
  const minutes = Math.ceil(seconds / 60);
  if (minutes < 60) return minutes + " min";
  return Math.floor(minutes / 60) + " h " + minutes % 60 + " min";
}

async function plan() {
  try {
    const { items, truncated } = await irori.callHost("host.downloads.list", {});
    if (!items.length) return panel([{ type: "text", text: pt ? "Fila visível vazia." : "No visible downloads." }]);
    let installs = 0, updates = 0, unknown = 0;
    for (const row of items) {
      if (!(row.download_size > 0)) unknown++;
      else if (row.kind === "install") installs += row.download_size;
      else updates += row.download_size;
    }
    const bytes = installs + updates;
    const children = [];
    if (bytes) children.push(
      { type: "stat_grid", columns: 2, items: [
        { label: pt ? "Instalações" : "Installs", value: size(installs) },
        { label: pt ? "Atualizações" : "Updates", value: size(updates) }
      ] },
      { type: "metric", label: pt ? "Volume conhecido" : "Known size", value: size(bytes) },
      { type: "metric", label: speed + " Mbps", value: estimate(bytes) },
      { type: "text", muted: true, text: pt ? "Tempo ideal para baixar tudo do início." : "Ideal time to transfer the full known size." }
    );
    if (unknown) children.push({ type: "metric", label: pt ? "Sem tamanho" : "Unknown sizes", value: String(unknown) });
    if (truncated) children.push({ type: "text", text: pt ? "Apenas os 100 primeiros itens." : "First 100 items only." });
    return panel(children);
  } catch {
    return panel([{ type: "text", text: pt ? "Fila indisponível." : "Queue unavailable." }]);
  }
}

irori.registerHook("ui.slot", plan);
irori.registerHook("ui.action", async ({ action_id }) => action_id === "refresh" ? { node: await plan() } : null);
