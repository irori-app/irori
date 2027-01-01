import {
  actions,
  allGamesTrigger,
  artwork,
  boolState,
  button,
  clock,
  column,
  definePack,
  drawer,
  enumState,
  extensionSlot,
  fr,
  grid,
  hudOverlay,
  logo,
  metadata,
  progress,
  rem,
  row,
  scene,
  searchTrigger,
  setState,
  spacer,
  title,
  toggleAllGames,
  toggleState,
  variant,
  virtualGrid,
  virtualOrbit,
  virtualRail,
  zStack,
} from "./irori-pack";
import { ORBIT_DEFAULTS, PALETTE } from "./tokens.ts";

export default definePack({
  manifest_version: 2,
  id: "community.aurora-unified",
  version: "1.0.0",
  name: "Aurora Unified",
  description:
    "Unified Desktop and Big Screen showcase theme with Z-stacked HUD overlays, unbounded virtual orbit, interactive scene state, 2D gamepad focus navigation, and an optional extension slot.",
  author: "Irori Examples",
  license: "MIT",
  targets: ["desktop", "bigpicture"],
  seed: {
    mode: "dark",
    background: PALETTE.background,
    surface: PALETTE.surface,
    foreground: PALETTE.foreground,
    accent: PALETTE.accent,
    highlight: PALETTE.highlight,
  },
  scenes: {
    "desktop.library": zStack({
      id: "desktop-stage",
      state: {
        show_meta: boolState(true),
        browse_mode: enumState("orbit", ["orbit", "rail"]),
      },
      drawer: drawer({
        id: "desktop-all-games",
        kind: "virtual_grid",
      }),
      layers: [
        artwork({
          id: "desktop-hero",
          source: "game.hero",
          fallback: "game.cover",
          vignette: "bottom_heavy",
          pointer_events: "passthrough",
        }),
        hudOverlay({
          id: "desktop-hud",
          anchor: "top",
          padding_rem: 1.5,
          gap_rem: 1.0,
          children: [
            row({
              id: "desktop-topbar",
              gap_rem: 0.75,
              children: [
                searchTrigger({
                  id: "desktop-search",
                  focus_neighbors: { right: "desktop-all-trigger", down: "desktop-actions" },
                }),
                allGamesTrigger({
                  id: "desktop-all-trigger",
                  on_press: toggleAllGames(),
                  focus_neighbors: {
                    left: "desktop-search",
                    right: "desktop-meta-btn",
                    down: "desktop-actions",
                  },
                }),
                button({
                  id: "desktop-meta-btn",
                  label: "Details",
                  on_press: toggleState("show_meta"),
                  focus_neighbors: {
                    left: "desktop-all-trigger",
                    right: "desktop-mode-btn",
                    down: "desktop-actions",
                  },
                }),
                button({
                  id: "desktop-mode-btn",
                  label: "Switch view",
                  on_press: toggleState("browse_mode"),
                  focus_neighbors: {
                    left: "desktop-meta-btn",
                    down: "desktop-actions",
                  },
                }),
                spacer({ id: "desktop-bar-spacer", grow: 1 }),
                clock({ id: "desktop-clock" }),
              ],
            }),
            grid({
              id: "desktop-hero-grid",
              columns: [fr(2), rem(20)],
              gap_rem: 1.5,
              when: "state.show_meta",
              children: [
                column({
                  id: "desktop-info-col",
                  gap_rem: 0.5,
                  children: [
                    logo({ id: "desktop-logo", when: "game.has_logo" }),
                    title({ id: "desktop-title", when: "!game.has_logo" }),
                    metadata({ id: "desktop-meta" }),
                    actions({
                      id: "desktop-actions",
                      focus_neighbors: {
                        up: "desktop-search",
                        right: "desktop-pulso-slot",
                        down: "desktop-orbit",
                      },
                    }),
                  ],
                }),
                extensionSlot({
                  id: "desktop-pulso-slot",
                  provider: "example.pulso",
                  slot: "weekly_pulse",
                  fallback_text: "Optional extension slot (example.pulso)",
                  focus_neighbors: {
                    left: "desktop-actions",
                    down: "desktop-orbit",
                  },
                }),
              ],
            }),
          ],
        }),
        virtualOrbit({
          id: "desktop-orbit",
          anchor: "bottom",
          height_rem: 16,
          when: "state.browse_mode == 'orbit'",
          orbit: ORBIT_DEFAULTS,
          variants: [variant({ input_mode: "gamepad", scale: 1.04 })],
          focus_neighbors: { up: "desktop-actions" },
        }),
        virtualRail({
          id: "desktop-rail",
          anchor: "bottom",
          height_rem: 14,
          when: "state.browse_mode == 'rail'",
          focus_neighbors: { up: "desktop-actions" },
        }),
      ],
    }),
    "desktop.game": zStack({
      id: "game-stage",
      layers: [
        artwork({
          id: "game-hero-art",
          source: "game.hero",
          fallback: "game.cover",
          vignette: "left_heavy",
          pointer_events: "passthrough",
        }),
        hudOverlay({
          id: "game-hud",
          anchor: "left",
          width_rem: 34,
          padding_rem: 2.0,
          gap_rem: 1.0,
          children: [
            logo({ id: "game-page-logo", when: "game.has_logo" }),
            title({ id: "game-page-title", when: "!game.has_logo" }),
            metadata({ id: "game-page-meta" }),
            progress({ id: "game-page-progress" }),
            actions({ id: "game-page-actions" }),
            extensionSlot({
              id: "game-page-slot",
              provider: "example.pulso",
              slot: "game_summary",
            }),
          ],
        }),
      ],
    }),
    "screen.home": zStack({
      id: "bp-home-stage",
      state: {
        rail_focus: enumState("recent", ["recent", "favourites"]),
      },
      drawer: drawer({
        id: "bp-all-games-drawer",
        kind: "virtual_grid",
      }),
      layers: [
        artwork({
          id: "bp-home-bg",
          source: "game.hero",
          fallback: "game.cover",
          vignette: "bottom_heavy",
          pointer_events: "passthrough",
        }),
        hudOverlay({
          id: "bp-home-hud",
          anchor: "top",
          padding_rem: 2.5,
          gap_rem: 1.25,
          children: [
            row({
              id: "bp-home-topbar",
              gap_rem: 1.0,
              children: [
                searchTrigger({
                  id: "bp-home-search",
                  focus_neighbors: { right: "bp-home-all", down: "bp-home-actions" },
                }),
                allGamesTrigger({
                  id: "bp-home-all",
                  on_press: toggleAllGames(),
                  focus_neighbors: {
                    left: "bp-home-search",
                    right: "bp-filter-recent",
                    down: "bp-home-actions",
                  },
                }),
                button({
                  id: "bp-filter-recent",
                  label: "Recent",
                  on_press: setState("rail_focus", "recent"),
                  focus_neighbors: {
                    left: "bp-home-all",
                    right: "bp-filter-fav",
                    down: "bp-home-actions",
                  },
                }),
                button({
                  id: "bp-filter-fav",
                  label: "Favourites",
                  on_press: setState("rail_focus", "favourites"),
                  focus_neighbors: {
                    left: "bp-filter-recent",
                    down: "bp-home-actions",
                  },
                }),
                spacer({ id: "bp-home-spacer", grow: 1 }),
                clock({ id: "bp-home-clock" }),
              ],
            }),
            column({
              id: "bp-home-spotlight",
              max_width_rem: 44,
              gap_rem: 0.75,
              children: [
                logo({ id: "bp-home-logo", when: "game.has_logo" }),
                title({ id: "bp-home-title", when: "!game.has_logo" }),
                metadata({ id: "bp-home-meta" }),
                actions({
                  id: "bp-home-actions",
                  focus_neighbors: { up: "bp-home-search", down: "bp-home-orbit" },
                }),
              ],
            }),
          ],
        }),
        virtualOrbit({
          id: "bp-home-orbit",
          anchor: "bottom",
          height_rem: 18,
          orbit: {
            visible: 7,
            follow_selection: true,
            curve: "coverflow",
            card_width_rem: 11,
            card_height_rem: 15,
            focus_scale: 1.2,
          },
          query: { source: "recent", sort: "recent_then_title" },
          when: "state.rail_focus == 'recent'",
          focus_neighbors: { up: "bp-home-actions" },
        }),
        virtualRail({
          id: "bp-home-fav-rail",
          anchor: "bottom",
          height_rem: 16,
          query: { source: "favourites", sort: "title" },
          when: "state.rail_focus == 'favourites'",
          focus_neighbors: { up: "bp-home-actions" },
        }),
      ],
    }),
    "screen.library": scene({
      root: column({
        id: "bp-lib-root",
        padding_rem: 2.0,
        gap_rem: 1.25,
        children: [
          row({
            id: "bp-lib-header",
            gap_rem: 1.0,
            children: [
              searchTrigger({
                id: "bp-lib-search",
                focus_neighbors: { down: "bp-lib-grid" },
              }),
              spacer({ id: "bp-lib-spacer", grow: 1 }),
              clock({ id: "bp-lib-clock" }),
            ],
          }),
          virtualGrid({
            id: "bp-lib-grid",
            grow: 1,
            query: { source: "filtered_library" },
            focus_neighbors: { up: "bp-lib-search" },
          }),
        ],
      }),
    }),
    "screen.launch": zStack({
      id: "bp-launch-stage",
      layers: [
        artwork({
          id: "bp-launch-bg",
          source: "game.hero",
          fallback: "game.cover",
          blur_rem: 1.5,
          vignette: "radial_vignette",
          pointer_events: "passthrough",
        }),
        hudOverlay({
          id: "bp-launch-hud",
          anchor: "center",
          max_width_rem: 36,
          gap_rem: 1.0,
          children: [
            logo({ id: "bp-launch-logo", when: "game.has_logo" }),
            title({ id: "bp-launch-title", when: "!game.has_logo" }),
            progress({ id: "bp-launch-progress" }),
            actions({ id: "bp-launch-actions" }),
          ],
        }),
      ],
    }),
  },
});
