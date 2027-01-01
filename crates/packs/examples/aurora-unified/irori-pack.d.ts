/**
 * Irori Declarative Pack SDK (`composition.version: 2`)
 *
 * Offline TypeScript definitions for authoring `pack.ts` themes with full IDE
 * autocomplete and type checking, requiring zero Node.js or `node_modules`.
 *
 * `irori pack check`, `irori pack build`, and `irori --pack-dev` strip type
 * annotations in Rust and evaluate `pack.ts` inside an isolated ephemeral
 * QuickJS compiler (`irori-ext-host` `pack.compile`) into a pure declarative
 * `manifest.json`. Zero JavaScript ever runs when the theme is installed.
 */

export type PackTarget = "desktop" | "bigpicture";
export type ThemeModePref = "auto" | "dark" | "light";
export type InputMode = "pointer" | "gamepad";
export type PointerEvents = "auto" | "passthrough";

export type GradientMask =
  | "none"
  | "bottom_heavy"
  | "top_heavy"
  | "left_heavy"
  | "right_heavy"
  | "radial_vignette";

export type Anchor =
  | "fill"
  | "top_left"
  | "top"
  | "top_right"
  | "left"
  | "center"
  | "right"
  | "bottom_left"
  | "bottom"
  | "bottom_right";

export type OrbitCurve = "arc" | "wheel" | "coverflow" | "ribbon";

export type KindV2 =
  | "row"
  | "column"
  | "grid"
  | "stack"
  | "drawer"
  | "virtual_grid"
  | "virtual_list"
  | "virtual_rail"
  | "virtual_orbit"
  | "extension_slot"
  | "artwork"
  | "logo"
  | "title"
  | "metadata"
  | "actions"
  | "progress"
  | "button"
  | "spacer"
  | "clock"
  | "search_trigger"
  | "all_games_trigger";

export type SurfaceId =
  | "desktop.library"
  | "desktop.game"
  | "screen.home"
  | "screen.library"
  | "screen.launch";

export interface ThemeSeed {
  mode?: ThemeModePref;
  background: string;
  surface: string;
  foreground: string;
  accent: string;
  highlight?: string;
}

export interface Inset {
  top_rem?: number;
  right_rem?: number;
  bottom_rem?: number;
  left_rem?: number;
}

export type GridTrack =
  | { unit: "fr"; value: number }
  | { unit: "rem"; value: number }
  | { unit: "percent"; value: number }
  | { unit: "auto" }
  | { unit: "min_max"; min_rem: number; max_fr: number };

export type CollectionSource =
  | "filtered_library"
  | "all_games"
  | "installed"
  | "favourites"
  | "recent"
  | "continue_playing"
  | "collection"
  | "platform"
  | "tag"
  | "extension";

export type CollectionSort =
  | "title"
  | "recent_then_title"
  | "playtime_desc"
  | "release_year_desc"
  | "critic_score_desc"
  | "added_desc";

export interface CollectionQuery {
  source?: CollectionSource;
  sort?: CollectionSort;
  filter_tag?: string;
  filter_platform?: string;
  filter_collection?: string;
  extension_provider?: string;
}

export interface OrbitConfig {
  visible?: number;
  follow_selection?: boolean;
  curve?: OrbitCurve;
  card_width_rem?: number;
  card_height_rem?: number;
  focus_scale?: number;
}

export interface DrawerSpec {
  id: string;
  kind?: "virtual_grid" | "virtual_list";
  trigger_label_key?: string;
}

export interface ExtensionSlotSpec {
  provider: string;
  slot: string;
  fallback_text?: string;
}

export interface FocusNeighbors {
  up?: string;
  down?: string;
  left?: string;
  right?: string;
}

export type StateDecl =
  | { type: "bool"; default: boolean }
  | { type: "enum"; default: string; variants: string[] };

export type StateAction =
  | { action: "set_state"; key: string; value: boolean | string }
  | { action: "toggle_state"; key: string }
  | { action: "toggle_all_games" }
  | { action: "open_search" }
  | { action: "open_appearance" };

export interface VariantRule {
  focused?: boolean;
  hovered?: boolean;
  selected?: boolean;
  running?: boolean;
  installed?: boolean;
  from_rem?: number;
  below_rem?: number;
  aspect_min?: number;
  input_mode?: InputMode;
  when?: string;
  visible?: boolean;
  opacity?: number;
  scale?: number;
  blur_rem?: number;
}

export interface NodeV2 {
  id: string;
  kind: KindV2;
  children?: NodeV2[];
  layers?: NodeV2[];
  columns?: GridTrack[];
  rows?: GridTrack[];
  z_index?: number;
  anchor?: Anchor;
  inset?: Inset;
  backdrop_blur_rem?: number;
  blur_rem?: number;
  vignette?: GradientMask;
  pointer_events?: PointerEvents;
  gap_rem?: number;
  padding_rem?: number;
  width_rem?: number;
  height_rem?: number;
  max_width_rem?: number;
  max_height_rem?: number;
  grow?: number;
  source?: string;
  fallback?: string;
  primary_only?: boolean;
  query?: CollectionQuery;
  orbit?: OrbitConfig;
  extension_slot?: ExtensionSlotSpec;
  on_press?: StateAction;
  label?: string;
  when?: string;
  variants?: VariantRule[];
  focus_neighbors?: FocusNeighbors;
}

export interface CompositionV2 {
  version: 2;
  root: NodeV2;
  state?: Record<string, StateDecl>;
  drawer?: DrawerSpec;
}

export interface SceneEntry {
  composition: CompositionV2;
}

export type NavLink = "library" | "downloads" | "stores" | "stats" | "settings" | "search";
export type TitleZone = "left" | "center" | "right";
export type TitleLink = Exclude<NavLink, "search"> | { link: NavLink; zone: TitleZone };

export interface NavigationNode {
  id: string;
  kind: string;
  style?: Record<string, unknown> & { title_links?: TitleLink[] };
  children?: NavigationNode[];
}

export interface NavigationScene {
  composition: { version: 1; root: NavigationNode };
  options?: Record<string, unknown>;
  motion?: Record<string, unknown>;
}

export interface DesktopPackConfig {
  mode?: ThemeModePref;
  colors?: Record<string, string>;
  font?: string;
  sidebar_style?: string;
  card_density?: string;
  wallpaper?: Record<string, unknown>;
}

export interface BigPicturePackConfig {
  seed?: ThemeSeed;
  accent?: string;
  surface?: string;
  osk_key?: string;
  font?: string;
  layout_preset?: string;
  carousel_density?: string;
  spotlight_height?: string;
  background?: Record<string, unknown>;
}

export interface PackManifestV2 {
  manifest_version: 2;
  id?: string;
  version?: string;
  name: string;
  description?: string;
  author?: string;
  license?: string;
  targets?: PackTarget[];
  seed?: ThemeSeed;
  desktop?: DesktopPackConfig;
  bigpicture?: BigPicturePackConfig;
  scenes?: Partial<Record<SurfaceId, SceneEntry>>
    & { "desktop.navigation"?: NavigationScene }
    & Record<string, SceneEntry | NavigationScene>;
  assets?: {
    preview?: string;
    fonts?: string[];
  };
}

export type NodeProps = Omit<NodeV2, "id" | "kind"> & { id?: string };

export declare function definePack(spec: PackManifestV2): PackManifestV2;

export declare function scene(opts: {
  root: NodeV2;
  state?: Record<string, StateDecl>;
  drawer?: DrawerSpec;
}): SceneEntry;

export declare function zStack(opts: {
  id?: string;
  layers: NodeV2[];
  state?: Record<string, StateDecl>;
  drawer?: DrawerSpec;
}): SceneEntry;

export declare function stack(opts: NodeProps): NodeV2;
export declare function hudOverlay(opts: NodeProps): NodeV2;
export declare function row(opts: NodeProps): NodeV2;
export declare function column(opts: NodeProps): NodeV2;
export declare function grid(opts: NodeProps): NodeV2;

export declare function drawer(opts: {
  id?: string;
  kind?: "virtual_grid" | "virtual_list";
  trigger_label_key?: string;
}): DrawerSpec;

export declare function virtualOrbit(
  opts?: NodeProps & { follow_selection?: boolean },
): NodeV2;
export declare function virtualRail(opts?: NodeProps): NodeV2;
export declare function virtualGrid(opts?: NodeProps): NodeV2;
export declare function virtualList(opts?: NodeProps): NodeV2;

export declare function extensionSlot(opts: {
  id?: string;
  provider: string;
  slot: string;
  fallback_text?: string;
  anchor?: Anchor;
  inset?: Inset;
  z_index?: number;
  width_rem?: number;
  height_rem?: number;
  when?: string;
  variants?: VariantRule[];
  focus_neighbors?: FocusNeighbors;
}): NodeV2;

export declare function artwork(opts?: NodeProps): NodeV2;
export declare function logo(opts?: NodeProps): NodeV2;
export declare function title(opts?: NodeProps): NodeV2;
export declare function metadata(opts?: NodeProps): NodeV2;
export declare function actions(opts?: NodeProps): NodeV2;
export declare function progress(opts?: NodeProps): NodeV2;
export declare function button(opts?: NodeProps): NodeV2;
export declare function spacer(opts?: NodeProps): NodeV2;
export declare function clock(opts?: NodeProps): NodeV2;
export declare function searchTrigger(opts?: NodeProps): NodeV2;
export declare function allGamesTrigger(opts?: NodeProps): NodeV2;

export declare function boolState(initial: boolean): StateDecl;
export declare function enumState(initial: string, variants: string[]): StateDecl;

export declare function setState(key: string, value: boolean | string): StateAction;
export declare function toggleState(key: string): StateAction;
export declare function toggleAllGames(): StateAction;
export declare function openSearch(): StateAction;
export declare function openAppearance(): StateAction;

export declare function fr(value: number): GridTrack;
export declare function rem(value: number): GridTrack;
export declare function pct(value: number): GridTrack;
export declare function autoTrack(): GridTrack;
export declare function minmax(min_rem: number, max_fr: number): GridTrack;
export declare function variant(rule: VariantRule): VariantRule;
