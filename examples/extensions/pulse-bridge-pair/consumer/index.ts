/// <reference path="../../../../crates/extensions/src/irori.d.ts" />
// Pulse Bridge Consumer: discovers `community.pulse-bridge-pair@^1.0` via
// `host.ext.capabilities`, reads exposed data zero-wake via `host.data.read`,
// triggers `refresh` via `host.ext.run`, reacts to `peer.data_changed`, and
// serves Command Palette `search.query`.

let lastMomentum: number | null = null;

irori.registerHook("peer.data_changed", async (payload: { extension?: string; key?: string; value?: unknown }) => {
  if (payload.extension === "community.pulse-bridge-pair" && payload.key === "momentum" && typeof payload.value === "number") {
    lastMomentum = payload.value;
  }
  return { observed: lastMomentum };
});

irori.registerHook("ui.slot", async () => ({
  type: "card",
  title: "Pulse Bridge Consumer",
  children: [{ type: "badge", label: `Momentum: ${lastMomentum ?? "n/a"}`, tone: "accent" }],
}));

irori.registerHook("ui.action", async () => {
  try {
    const caps = await irori.callHost("host.ext.capabilities", { extension: "community.pulse-bridge-pair" });
    if (caps.commands.includes("refresh")) {
      await irori.callHost("host.ext.run", { extension: "community.pulse-bridge-pair", command: "refresh", args: {} });
    }
    const read = await irori.callHost("host.data.read", { extension: "community.pulse-bridge-pair", key: "momentum" });
    if (typeof read === "number") lastMomentum = read;
    return { notice: `Synced momentum: ${lastMomentum ?? "n/a"}`, momentum: lastMomentum };
  } catch {
    return { notice: "Pulse provider unavailable" };
  }
});

irori.registerHook("search.query", async ({ query }: { keyword: string; query: string }) => {
  let score = lastMomentum;
  try {
    const read = await irori.callHost("host.data.read", { extension: "community.pulse-bridge-pair", key: "momentum" });
    if (typeof read === "number") score = read;
  } catch {
    // Offline fallback.
  }
  return [
    {
      id: "pulse-sync",
      title: `Pulse Momentum (${score ?? "offline"}): ${query}`,
      subtitle: "Run provider refresh via host.ext.run",
      command: "sync_from_provider",
    },
  ];
});
