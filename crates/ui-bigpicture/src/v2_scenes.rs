//! 10-foot Big Screen bridge for freeform `composition.version: 2` scenes
//! (`screen.home`, `screen.library`, `screen.launch`) using `irori_ui::hooks::v2_scene`.
//!
//! Preserves 10-foot shell recovery invariants:
//! - Controller `Guide` / `Home`, `Menu`, `PrevPage`, and `NextPage` are never
//!   queued into a v2 scene so the native System menu, `TrialBar`, and tab rail
//!   remain reachable even if a theme hides all chrome.
//! - `--safe-mode` / boot-guard suppression disables v2 scenes immediately.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, App, SharedString, Window};
use irori_core::{GameId, GameInfo};
use irori_packs::scenes::v2::{InputMode, PreparedV2};
use irori_ui::gamepad::GamepadInput;
use irori_ui::hooks::v2_scene::V2SceneInput;

use crate::pack_runtime::{ActiveBpPack, is_addons_suppressed};

type GameIdCallback = Rc<dyn Fn(GameId, &mut Window, &mut App)>;
type GameCallback = Rc<dyn Fn(Arc<GameInfo>, &mut Window, &mut App)>;
type WindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Monotonic pending-gamepad queue bridging `BigPictureView::route_input` into
/// the active 10-foot v2 scene without leaking `Guide` or `Menu`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct BpV2InputState {
    seq: u64,
    pending: Option<(u64, GamepadInput)>,
}

impl BpV2InputState {
    /// Queue a directional or action gamepad input for the active v2 scene.
    /// Returns `false` for protected shell-escape inputs (`Guide`, `Menu`,
    /// `PrevPage`, `NextPage`) so the native Big Picture shell always handles them.
    pub fn push(&mut self, input: GamepadInput) -> bool {
        if !matches!(
            input,
            GamepadInput::Up
                | GamepadInput::Down
                | GamepadInput::Left
                | GamepadInput::Right
                | GamepadInput::Confirm
                | GamepadInput::Back
        ) {
            return false;
        }
        self.seq = self.seq.wrapping_add(1);
        self.pending = Some((self.seq, input));
        true
    }

    pub fn pending(&self) -> Option<(u64, GamepadInput)> {
        self.pending
    }
}

/// Inputs bundled for a 10-foot Big Screen v2 scene render.
pub struct BpV2RenderArgs {
    pub games: Arc<[Arc<GameInfo>]>,
    pub selected: Option<Arc<GameInfo>>,
    pub active_filter: SharedString,
    pub pending_gamepad: Option<(u64, GamepadInput)>,
    pub on_open_game: Option<GameIdCallback>,
    pub on_play_game: Option<GameCallback>,
    pub on_open_search: Option<WindowCallback>,
    pub on_open_appearance: Option<WindowCallback>,
}

/// Map the current Big Picture navigation surface to its theme scene ID.
pub fn screen_id_for(page_is_overview: Option<bool>, is_library_tab: bool) -> Option<&'static str> {
    match page_is_overview {
        Some(true) => Some("screen.launch"),
        Some(false) => None,
        None if is_library_tab => Some("screen.library"),
        None => Some("screen.home"),
    }
}

/// Resolve an active Big Screen `composition.version: 2` scene if not suppressed
/// by safe mode and not explicitly disabled in `ui.scenes`.
pub fn active_v2_scene(
    pack: Option<&ActiveBpPack>,
    scene_id: &'static str,
    cx: &App,
) -> Option<Arc<PreparedV2>> {
    if is_addons_suppressed(cx) {
        return None;
    }
    let choice = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .scenes
        .get(scene_id);
    if choice.is_some_and(|c| !c.layout) {
        return None;
    }
    pack?.v2_scene(scene_id)
}

/// Render an active 10-foot `composition.version: 2` scene for `screen.home`,
/// `screen.library`, or `screen.launch`.
pub fn render_bp_v2_scene(
    pack: Option<&ActiveBpPack>,
    scene_id: &'static str,
    args: BpV2RenderArgs,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let prepared = active_v2_scene(pack, scene_id, cx)?;
    let options = pack.and_then(|p| p.options.clone());
    V2SceneInput {
        scene_id,
        prepared,
        games: args.games,
        selected: args.selected,
        active_filter: args.active_filter,
        options,
        input_mode: InputMode::Gamepad,
        is_big_screen: true,
        on_select: None,
        on_open_game: args.on_open_game,
        on_play_game: args.on_play_game,
        on_open_search: args.on_open_search,
        on_open_appearance: args.on_open_appearance,
        native_grid: None,
        pending_gamepad: args.pending_gamepad,
    }
    .render(window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_packs::PackManifest;

    #[test]
    fn shell_escape_inputs_are_never_queued_into_v2_scenes() {
        let mut st = BpV2InputState::default();
        assert!(!st.push(GamepadInput::Guide));
        assert!(!st.push(GamepadInput::Menu));
        assert!(!st.push(GamepadInput::PrevPage));
        assert!(!st.push(GamepadInput::NextPage));
        assert_eq!(st.pending(), None);

        assert!(st.push(GamepadInput::Right));
        assert_eq!(st.pending(), Some((1, GamepadInput::Right)));
        assert!(st.push(GamepadInput::Confirm));
        assert_eq!(st.pending(), Some((2, GamepadInput::Confirm)));
    }

    #[test]
    fn screen_id_mapping_keeps_options_native() {
        assert_eq!(screen_id_for(Some(true), false), Some("screen.launch"));
        assert_eq!(screen_id_for(Some(false), false), None);
        assert_eq!(screen_id_for(None, false), Some("screen.home"));
        assert_eq!(screen_id_for(None, true), Some("screen.library"));
    }

    #[test]
    fn unified_pack_compiles_big_screen_v2_scenes() {
        let raw = r##"{
            "manifest_version": 2,
            "id": "demo.unified",
            "name": "Unified Demo",
            "version": "1.0.0",
            "author": "Irori",
            "scenes": {
                "screen.home": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "home-root",
                            "kind": "stack",
                            "layers": [
                                { "id": "hero", "kind": "artwork", "z_index": 0 },
                                { "id": "orbit", "kind": "virtual_orbit", "z_index": 1 }
                            ]
                        }
                    }
                },
                "screen.library": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "lib-root",
                            "kind": "virtual_grid"
                        }
                    }
                },
                "screen.launch": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "launch-root",
                            "kind": "column",
                            "children": [
                                { "id": "title", "kind": "title" },
                                { "id": "actions", "kind": "actions" }
                            ]
                        }
                    }
                }
            }
        }"##;
        let manifest: PackManifest = serde_json::from_str(raw).unwrap();
        let mut diags = Vec::new();
        let compiled = irori_packs::scenes::Compiled::read(&manifest, &mut diags);
        assert!(
            compiled
                .0
                .get("screen.home")
                .and_then(|s| s.v2.as_ref())
                .is_some()
        );
        assert!(
            compiled
                .0
                .get("screen.library")
                .and_then(|s| s.v2.as_ref())
                .is_some()
        );
        assert!(
            compiled
                .0
                .get("screen.launch")
                .and_then(|s| s.v2.as_ref())
                .is_some()
        );
    }

    #[gpui_kit::test]
    fn render_bp_v2_scene_threads_resolved_pack_options_for_when_expressions(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::collections::BTreeMap;
        use std::sync::{Mutex, OnceLock};

        use gpui_kit::{IntoElement as _, div};
        use irori_core::Paths;
        use irori_packs::scenes::v2::{EvalContext, LibraryBinding, SessionBinding};
        use irori_services::Backend;
        use irori_settings_schema::settings::PackSlotsPrefs;
        use irori_ui::hooks::Hooks;
        use serde_json::{Value, json};

        use crate::pack_runtime::{BpPacksRuntime, load_bp_pack_assets};
        use crate::theme::BpUserOverrides;

        type CapturedBpScene = (Option<Arc<BTreeMap<String, Value>>>, bool);
        static BP_CAPTURED: OnceLock<Mutex<Option<CapturedBpScene>>> = OnceLock::new();

        fn capture_bp(input: V2SceneInput, _w: &mut Window, _cx: &mut App) -> AnyElement {
            let eval_ctx = EvalContext {
                game: None,
                library: LibraryBinding {
                    total_count: 0,
                    filtered_count: 0,
                    installed_count: 0,
                    active_filter: "",
                },
                session: SessionBinding {
                    clock_hm: "12:00",
                    active_downloads: 0,
                    controller_connected: true,
                },
                options: input.options.as_deref(),
                state: None,
                ext_data: None,
            };
            let when_result = input
                .prepared
                .root
                .children
                .first()
                .and_then(|c| c.when_expr.as_ref())
                .is_some_and(|expr| expr.eval_bool(&eval_ctx));
            *BP_CAPTURED.get_or_init(|| Mutex::new(None)).lock().unwrap() =
                Some((input.options.clone(), when_result));
            div().into_any_element()
        }

        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });

        cx.executor().allow_parking();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");

        let pack_id = "community.v2-bp-opts";
        let packs_root = Paths::get().data.join("packs");
        let pack_dir = packs_root.join(pack_id);
        std::fs::create_dir_all(&pack_dir).unwrap();
        // Avoid raw `"bigpicture.*"` string literals inside `crates/ui-bigpicture/src/`
        // so `irori-bigpicture::catalog_tests` does not treat pack option targets as i18n keys.
        let manifest_json = json!({
            "manifest_version": 2,
            "id": pack_id,
            "name": "V2 Big Screen Options",
            "version": "1.0.0",
            "targets": ["bigpicture"],
            "seed": {
                "mode": "dark",
                "background": "#101218",
                "surface": "#181c26",
                "foreground": "#f1f3f5",
                "accent": "#ff6b2c"
            },
            "options": {
                "version": 1,
                "fields": [
                    {
                        "id": "game_accent",
                        "label": "Game accent",
                        "target": concat!("big", "picture.auto_accent"),
                        "control": { "type": "toggle", "default": false }
                    },
                    {
                        "id": "home_preset",
                        "label": "Home preset",
                        "target": concat!("big", "picture.layout_preset"),
                        "control": {
                            "type": "select",
                            "default": "cinema",
                            "choices": [
                                { "value": "cinema", "label": "Cinema" },
                                { "value": "showcase", "label": "Showcase" }
                            ]
                        }
                    }
                ]
            },
            "scenes": {
                "screen.home": {
                    "composition": {
                        "version": 2,
                        "root": {
                            "id": "home-root",
                            "kind": "column",
                            "children": [
                                {
                                    "id": "accent-showcase",
                                    "kind": "title",
                                    "when": "options.game_accent && options.home_preset == 'showcase'"
                                }
                            ]
                        }
                    }
                }
            }
        });
        std::fs::write(
            pack_dir.join("manifest.json"),
            serde_json::to_vec(&manifest_json).unwrap(),
        )
        .unwrap();

        let slots = PackSlotsPrefs {
            primary_pack: Some(pack_id.into()),
            ..Default::default()
        };
        let manifest = backend.packs.get_installed(pack_id).unwrap().manifest;

        cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend.clone(), cx);
            cx.set_global(Hooks {
                v2_scene: Some(capture_bp),
                ..Default::default()
            });
        });
        let win = cx.add_empty_window();
        let mut runtime = BpPacksRuntime::default();
        let overrides = BpUserOverrides::default();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");

        // 1. Default options (`game_accent: false`, `home_preset: "cinema"`).
        let assets_default = rt
            .block_on(load_bp_pack_assets(
                packs_root.clone(),
                "en".into(),
                slots.clone(),
                backend.clone(),
            ))
            .expect("load_bp_pack_assets default");
        win.update(|window, cx| {
            let active = runtime
                .apply_loaded(assets_default, &overrides, cx)
                .expect("active bp pack");
            let rendered = render_bp_v2_scene(
                Some(&active),
                "screen.home",
                BpV2RenderArgs {
                    games: Arc::from([]),
                    selected: None,
                    active_filter: SharedString::default(),
                    pending_gamepad: None,
                    on_open_game: None,
                    on_play_game: None,
                    on_open_search: None,
                    on_open_appearance: None,
                },
                window,
                cx,
            );
            assert!(rendered.is_some());
        });
        let (opts1, eval1) = BP_CAPTURED.get().unwrap().lock().unwrap().take().unwrap();
        assert_eq!(
            opts1.as_deref().and_then(|m| m.get("game_accent")),
            Some(&json!(false))
        );
        assert_eq!(
            opts1.as_deref().and_then(|m| m.get("home_preset")),
            Some(&json!("cinema"))
        );
        assert!(!eval1);

        // 2. Saved options (`game_accent: true`, `home_preset: "showcase"`).
        backend
            .packs
            .change_option(&manifest, "game_accent", Some(json!(true)))
            .unwrap();
        backend
            .packs
            .change_option(&manifest, "home_preset", Some(json!("showcase")))
            .unwrap();
        let assets_updated = rt
            .block_on(load_bp_pack_assets(
                packs_root,
                "en".into(),
                slots,
                backend.clone(),
            ))
            .expect("load_bp_pack_assets updated");
        win.update(|window, cx| {
            let active = runtime
                .apply_loaded(assets_updated, &overrides, cx)
                .expect("active bp pack updated");
            let rendered = render_bp_v2_scene(
                Some(&active),
                "screen.home",
                BpV2RenderArgs {
                    games: Arc::from([]),
                    selected: None,
                    active_filter: SharedString::default(),
                    pending_gamepad: None,
                    on_open_game: None,
                    on_play_game: None,
                    on_open_search: None,
                    on_open_appearance: None,
                },
                window,
                cx,
            );
            assert!(rendered.is_some());
        });
        let (opts2, eval2) = BP_CAPTURED.get().unwrap().lock().unwrap().take().unwrap();
        assert_eq!(
            opts2.as_deref().and_then(|m| m.get("game_accent")),
            Some(&json!(true))
        );
        assert_eq!(
            opts2.as_deref().and_then(|m| m.get("home_preset")),
            Some(&json!("showcase"))
        );
        assert!(eval2);
    }
}
