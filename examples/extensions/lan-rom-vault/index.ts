/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// LAN ROM Vault: offline-safe store adapter demonstrating local/NAS ROM
// catalog integration with irori.html.parse HTML scraping and ROM entries.

interface VaultEntry {
  app_name: string;
  title: string;
  genres: string[];
  installable: boolean;
}

const SAMPLE_HTML = `
  <ul class="roms">
    <li data-id="snes-chrono" data-genre="RPG">Chrono Vault Demo</li>
    <li data-id="gba-lantern" data-genre="Strategy">Lantern Tactics Demo</li>
  </ul>
`;

function parseCatalog(html: string): VaultEntry[] {
  const doc = irori.html.parse(html);
  return doc.all("li[data-id]").map((el) => ({
    app_name: el.attr("data-id") ?? "rom-unknown",
    title: el.text().trim(),
    genres: [el.attr("data-genre") ?? "Retro", "Retro"],
    installable: true,
  }));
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

irori.registerHook("store.games", () => parseCatalog(SAMPLE_HTML));
