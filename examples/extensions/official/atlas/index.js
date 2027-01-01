// Both charts use the same order. Group small sources into the last bar.
const pt = irori.settings.language === "pt_BR";
irori.registerHook("collection.filter", ({ games }) => {
  const stores = new Map();
  for (const g of games) {
    if (!stores.has(g.runner)) stores.set(g.runner, { installed: [], missing: [], total: 0 });
    const store = stores.get(g.runner);
    store.total++;
    (g.is_installed ? store.installed : store.missing).push(g.key);
  }
  const rows = [...stores.entries()].sort((a, b) => b[1].total - a[1].total);
  const labels = rows.slice(0, 4).map(([id]) => id.length > 10 ? id.slice(0, 9) + "…" : id);
  if (rows.length > 4) labels.push(pt ? "Outras" : "Other");

  function distribution(id, name) {
    const game_keys = [], series = labels.map(() => 0);
    rows.forEach(([, row], i) => {
      series[Math.min(i, 4)] += row[id].length;
      for (const key of row[id]) game_keys.push(key);
    });
    return { id, name, ranked: true, game_keys, metric: game_keys.length,
      caption: labels.join(" · ") || (pt ? "Biblioteca vazia" : "Empty library"), series };
  }
  return [
    distribution("installed", pt ? "Instalados por loja" : "Installed by store"),
    distribution("missing", pt ? "Não instalados por loja" : "Not installed by store")
  ];
});
irori.registerHook("ui.slot", () => ({
  type: "card", title: pt ? "Mapa de lojas" : "Store breakdown",
  children: ["installed", "missing"].map(collection => ({ type: "summary", source: "irori.atlas", collection }))
}));
