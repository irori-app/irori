use super::*;

#[test]
fn strips_types_interfaces_imports_and_assertions_while_keeping_js() {
    let ts = r##"
import type { PackDef } from "./irori-pack.d.ts";
import { definePack, type SceneNode, zStack } from "./irori-pack.d.ts";

interface LocalPalette {
  accent: string;
}

type Mode = "desktop" | "bigpicture";

const palette: LocalPalette = { accent: "#4FD1C5" };
const mode = ("desktop" as Mode);

function makeHud(title: string, compact?: boolean): { id: string } {
  const label = compact ? "short" : title;
  return { id: label } satisfies { id: string };
}

export default definePack({
  id: "studio.demo",
  accent: palette.accent,
  mode,
  hud: makeHud("Console Deck", false),
});
"##;
    let js = strip_typescript(ts).unwrap();
    assert!(!js.contains("import type"));
    assert!(!js.contains("interface LocalPalette"));
    assert!(!js.contains("type Mode"));
    assert!(!js.contains("as Mode"));
    assert!(!js.contains("satisfies"));
    assert!(js.contains("import { definePack, zStack } from \"./irori-pack.d.ts\""));
    assert!(js.contains("compact ? \"short\" : title"));
    assert!(js.contains("export default definePack("));
}

#[test]
fn preserves_as_aliases_in_named_exports_and_extensionless_sdk_imports() {
    let ts = r##"
import { definePack as dp } from "./irori-pack";
const helper = 1;
export { type LocalOnly, helper as exportedHelper };
export default dp({ id: "studio.alias" });
"##;
    let js = strip_typescript(ts).unwrap();
    assert!(js.contains("import { definePack as dp } from \"./irori-pack\""));
    assert!(js.contains("export { helper as exportedHelper }"));
    assert!(!js.contains("LocalOnly"));
}

#[test]
fn strips_extension_hook_typescript_annotations() {
    let ts = r##"
interface TrackerState {
  unlocked: number;
  title?: string;
}
type SlotResult = { type: string; label: string };
const cache: Record<string, TrackerState> = {};
irori.registerHook("ui.slot", async (payload: { title: string }): Promise<SlotResult> => {
  const count: number = cache[payload.title]?.unlocked ?? 0;
  return { type: "badge", label: `${count}` } as SlotResult;
});
"##;
    let js = strip_typescript(ts).unwrap();
    assert!(!js.contains("interface TrackerState"));
    assert!(!js.contains("type SlotResult"));
    assert!(!js.contains(": Record<"));
    assert!(!js.contains("Promise<SlotResult>"));
    assert!(!js.contains("as SlotResult"));
    assert!(js.contains("const cache") && js.contains("= {};"));
    assert!(js.contains("irori.registerHook(\"ui.slot\", async (payload)"));
}

#[test]
fn strips_destructured_parameter_type_annotations() {
    let ts = r##"
irori.registerHook("collection.filter", async ({ games }: { games: Array<{ key: string }> }) => {
  return { collections: games.map(([a, b]: [string, number]) => a) };
});
"##;
    let js = strip_typescript(ts).unwrap();
    assert!(!js.contains("Array<"));
    assert!(!js.contains("[string, number]"));
    assert!(js.contains("async ({ games } ) =>") || js.contains("async ({ games }) =>"));
}
