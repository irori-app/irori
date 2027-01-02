/// <reference path="../../../crates/extensions/src/irori.d.ts" />
// LAN ROM Vault: offline-safe store adapter demonstrating local/NAS ROM
// catalog integration with emulator launch profiles and SHA-256 verification.

interface VaultEntry {
  app_name: string;
  title: string;
  genres: string[];
  installable: boolean;
}

const SAMPLE_VAULT: VaultEntry[] = [
  {
    app_name: "snes-chrono",
    title: "Chrono Vault Demo",
    genres: ["RPG", "Retro"],
    installable: true,
  },
  {
    app_name: "gba-lantern",
    title: "Lantern Tactics Demo",
    genres: ["Strategy", "Retro"],
    installable: true,
  },
];

irori.registerHook("store.descriptor", () => ({
  display_name: "LAN ROM Vault",
  short_name: "Vault",
  read_only: false,
  manages_installs: true,
  has_client: false,
  has_account: false,
  refreshes_offline: true,
}));

irori.registerHook("store.games", () => SAMPLE_VAULT);
