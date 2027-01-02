/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// LAN ROM Vault: local/NAS/Tailscale store adapter demonstrating `http.local`,
// `irori.html.parse`, `files.space`, `emulators.list`, authenticated ROM
// download plans (with secret header + SHA-256), and Emulator launch specs.

interface VaultEntry {
  app_name: string;
  title: string;
  genres: string[];
  installable: boolean;
  rom_file: string;
  sha256: string;
  system: string;
}

const FALLBACK_HTML = `
  <ul class="roms">
    <li data-id="snes-chrono" data-genre="RPG" data-system="snes" data-file="chrono.sfc" data-sha="e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855">Chrono Vault Demo</li>
    <li data-id="gba-lantern" data-genre="Strategy" data-system="gba" data-file="lantern.gba" data-sha="e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855">Lantern Tactics Demo</li>
  </ul>
`;

function parseCatalog(html: string): VaultEntry[] {
  const doc = irori.html.parse(html);
  return doc.all("li[data-id]").map((el) => ({
    app_name: el.attr("data-id") ?? "rom-unknown",
    title: el.text().trim(),
    genres: [el.attr("data-genre") ?? "Retro", "Retro"],
    installable: true,
    rom_file: el.attr("data-file") ?? "game.rom",
    sha256: el.attr("data-sha") ?? "",
    system: el.attr("data-system") ?? "snes",
  }));
}

function vaultOrigin(): string {
  const raw = typeof irori.settings?.vault_url === "string" ? irori.settings.vault_url.trim() : "";
  return raw || "http://127.0.0.1:8080";
}

irori.registerHook("store.descriptor", () => ({
  display_name: "LAN ROM Vault",
  short_name: "Vault",
  read_only: false,
  manages_installs: true,
  has_client: false,
  has_account: false,
  refreshes_offline: true,
}));

irori.registerHook("store.games", async () => {
  const base = vaultOrigin();
  try {
    const res = await irori.callHost("host.http.local", {
      url: `${base}/roms.html`,
      method: "GET",
      origin_setting: "vault_url",
    });
    if (res.status >= 200 && res.status < 300 && res.body) {
      return parseCatalog(res.body);
    }
  } catch {
    // Offline or unconfigured LAN origin falls back to bundled fixture HTML.
  }
  return parseCatalog(FALLBACK_HTML);
});

irori.registerHook("store.download_plan", async (payload: { app_name: string }) => {
  const base = vaultOrigin();
  const entry = parseCatalog(FALLBACK_HTML).find((e) => e.app_name === payload.app_name) ?? parseCatalog(FALLBACK_HTML)[0];
  let hasToken = false;
  try {
    const sec = await irori.callHost("host.secrets.has", { key: "api_token" });
    hasToken = sec.has;
  } catch {
    hasToken = false;
  }
  return {
    version: "1.0.0",
    files: [
      {
        path: entry.rom_file,
        size: 1024,
        sha256: entry.sha256,
        urls: [`${base}/roms/${entry.rom_file}`],
        auth: hasToken ? { secret: "api_token", header: "Authorization", scheme: "Bearer" } : undefined,
      },
    ],
  };
});

irori.registerHook("store.launch_plan", async (payload: { app_name: string; install_path: string | null }) => {
  const entry = parseCatalog(FALLBACK_HTML).find((e) => e.app_name === payload.app_name) ?? parseCatalog(FALLBACK_HTML)[0];
  let emulatorId = "retroarch";
  try {
    const emus = await irori.callHost("host.emulators.list", {});
    const matched = emus.items.find((e) => e.installed && e.systems.includes(entry.system));
    if (matched) emulatorId = matched.id;
  } catch {
    // Fallback to default emulator profile.
  }
  return {
    kind: "emulator",
    emulator_id: emulatorId,
    rom_path: payload.install_path ? `${payload.install_path}/${entry.rom_file}` : entry.rom_file,
  };
});
