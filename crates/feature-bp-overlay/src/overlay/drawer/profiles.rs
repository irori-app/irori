//! Profile drafts. Session tests only write MangoHud's transient file. Saving uses the
//! game's launch settings and never installs a layer or restarts a running game.
use super::{
    DrawerItem as Item, DrawerRow as Row, OverlayDrawerView, rows::DrawerRowSpec as Spec,
    state::SectionHeader, studio,
};
use gpui_kit::{App, Context, Global, SharedString, assets::IconName as I};
use irori_services::mangohud::MangoState;
use irori_settings_schema::{GameHudMode, GameHudSettings, GameSettings, LsfgSettings};
use irori_ui::i18n::t;
use irori_ui_bigpicture::performance::Readiness;
use irori_ui_dialogs::perf::{
    MakoQuality as Grade,
    perf_domain::{FrameGenMethod as Method, step_slice},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Preset {
    Economy,
    #[default]
    Balanced,
    Performance,
    Cinema,
    Competitive,
    Custom,
}
use Preset::*;

impl Preset {
    pub(super) const ALL: [Self; 6] = [Economy, Balanced, Performance, Cinema, Competitive, Custom];
    pub(super) fn label(self) -> SharedString {
        t(match self {
            Economy => "bigpicture.overlay.drawer.eco",
            Balanced => "settings.framegen.mako.mode_balanced",
            Performance => "bigpicture.quick.tab.performance",
            Cinema => "bigpicture.overlay.drawer.cinema",
            Competitive => "bigpicture.overlay.drawer.competitive",
            Custom => "settings.hud.preset.custom",
        })
    }
    fn settings(self, custom: MangoState) -> MangoState {
        let (fps_limit, visible) = match self {
            Economy => (Some(30), false),
            Balanced => (Some(45), false),
            Performance => (Some(60), true),
            Cinema => (Some(30), false),
            Competitive => (None, true),
            Custom => return custom,
        };
        MangoState {
            limits: true,
            fps_limit,
            visible,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Choose,
    Generation,
    Scaling,
    Save,
    Restore,
}
use Action::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum GenerationPlan {
    #[default]
    Keep,
    Off,
    Quality,
    Balanced,
    Speed,
}
use GenerationPlan as Gen;
impl Gen {
    fn label(self) -> SharedString {
        t(match self {
            Self::Keep => "bigpicture.overlay.drawer.keep",
            Self::Off => "bigpicture.perf.inactive",
            Self::Quality => "settings.framegen.afmf.mode_quality",
            Self::Balanced => "settings.framegen.mako.mode_balanced",
            Self::Speed => "settings.framegen.afmf.mode_performance",
        })
    }
}
#[derive(Default, Copy, Clone)]
pub(super) struct Draft {
    pub(super) preset: Preset,
    gen_plan: Gen,
    scale: Option<bool>,
}
impl Draft {
    fn new(preset: Preset, method: Method) -> Self {
        let gen_plan = match (preset, method) {
            (_, Method::Off) | (Custom, _) => Gen::Keep,
            (Economy | Competitive, _) => Gen::Off,
            (_, Method::LsfgVk | Method::Mako) => match preset {
                Cinema => Gen::Quality,
                Performance => Gen::Speed,
                _ => Gen::Balanced,
            },
            _ => Gen::Keep,
        };
        let scale = match (method, preset) {
            (Method::Mako, Performance) => Some(true),
            (Method::Mako, Cinema) => Some(false),
            _ => None,
        };
        Self {
            preset,
            gen_plan,
            scale,
        }
    }

    fn apply_generation(self, method: Method, game: &mut GameSettings) {
        if self.gen_plan == Gen::Off {
            game.lsfg.enabled = false;
            game.smooth_motion = false;
            game.afmf.enabled = false;
            return;
        }
        let grade = match self.gen_plan {
            Gen::Quality => Some(Grade::Quality),
            Gen::Balanced => Some(Grade::Balanced),
            Gen::Speed => Some(Grade::Performance),
            _ => None,
        };
        if let Some(grade) = grade {
            studio::apply_grade(method, grade, &mut game.lsfg)
        }
        if method == Method::Mako
            && let Some(upscale) = self.scale
        {
            game.lsfg.scaling_method = if upscale { "mako" } else { "native" }.into();
            if upscale {
                game.lsfg.scaling_factor = 125
            }
        }
    }
}

// Record only fields touched by a profile. Never roll back independent changes
// (controller bindings, runner, game path, etc.) or apply one launch's undo to another.
#[derive(Clone, PartialEq)]
struct Snapshot {
    hud: GameHudSettings,
    limit: bool,
    cap: String,
    layer: LsfgSettings,
    afmf: bool,
    smooth: bool,
}

impl Snapshot {
    fn read(g: &GameSettings) -> Self {
        Self {
            hud: g.game_hud.clone(),
            limit: g.enable_dxvk_fps_limit,
            cap: g.dxvk_fps_cap.clone(),
            layer: g.lsfg.clone(),
            afmf: g.afmf.enabled,
            smooth: g.smooth_motion,
        }
    }
    fn write(self, g: &mut GameSettings) {
        g.game_hud = self.hud;
        g.enable_dxvk_fps_limit = self.limit;
        g.dxvk_fps_cap = self.cap;
        g.lsfg = self.layer;
        g.afmf.enabled = self.afmf;
        g.smooth_motion = self.smooth;
    }
}

struct LastEdit {
    game: irori_core::GameId,
    launch: Option<std::time::Instant>,
    saved: Option<(Snapshot, Snapshot)>,
    session: Option<(MangoState, MangoState)>,
}
impl Global for LastEdit {}

impl OverlayDrawerView {
    fn last<'a>(&self, cx: &'a App) -> Option<&'a LastEdit> {
        cx.try_global::<LastEdit>()
            .filter(|e| e.game == self.game_id && e.launch == self.live.started)
    }
    fn history_mut<'a>(&self, cx: &'a mut App) -> &'a mut LastEdit {
        if self.last(cx).is_none() {
            cx.set_global(LastEdit {
                game: self.game_id.clone(),
                launch: self.live.started,
                saved: None,
                session: None,
            });
        }
        cx.global_mut::<LastEdit>()
    }
    pub(super) fn remember_session(&self, cx: &mut App) {
        self.history_mut(cx).session = self.live.undo.zip(self.live.hud);
    }
    pub(super) fn session_undo(&self, current: Option<MangoState>, cx: &App) -> Option<MangoState> {
        let (before, after) = self.last(cx)?.session?;
        (Some(after) == current).then_some(before)
    }
    fn restorable(&self, cx: &App) -> Option<()> {
        let (_, after) = self.last(cx)?.saved.as_ref()?;
        (*after == Snapshot::read(&self.game_settings)).then_some(())
    }
    fn supported_engine(&self) -> Method {
        if cfg!(target_os = "linux") && self.readiness() == Readiness::Ready {
            self.engine_method()
        } else {
            Method::Off
        }
    }
    pub(super) fn set_preset(&mut self, preset: Preset, cx: &App) {
        let snap = self.perf_snapshot(cx);
        let base = self.live.hud.filter(|h| h.limits).unwrap_or(MangoState {
            limits: true,
            visible: snap.hud_enabled,
            fps_limit: snap.hud_profile.fps_limit,
        });
        self.live.trial = Some(preset.settings(base));
        self.draft = Draft::new(preset, self.supported_engine());
    }
    pub(super) fn profile_items(&self, cx: &App) -> Vec<Item> {
        let mut rows = vec![
            Item::plain(Row::Plan(Choose)),
            Item::plain(Row::TrialFps),
            Item::plain(Row::TrialHud),
        ];
        let engine = self.supported_engine();
        if engine != Method::Off {
            rows.push(Item::headed(
                SectionHeader::RequiresRestart,
                Row::Plan(Generation),
            ));
            if engine == Method::Mako && self.draft.gen_plan != Gen::Off {
                rows.push(Item::plain(Row::Plan(Scaling)))
            }
        }
        if self.trial_allowed() {
            rows.push(Item::plain(Row::ApplyTrial))
        }
        if self.live.undo.is_some() {
            rows.push(Item::plain(Row::UndoSession))
        }
        rows.push(Item::plain(Row::Plan(Save)));
        if self.restorable(cx).is_some() {
            rows.push(Item::plain(Row::Plan(Restore)))
        }
        rows
    }
    pub(super) fn plan_spec(&self, action: Action) -> Spec {
        match action {
            Choose => Spec::stepper(
                "ov-preset",
                I::SlidersHorizontal,
                t("bigpicture.quick.profile"),
                self.draft.preset.label(),
            ),
            Generation => Spec::stepper(
                "ov-engine-plan",
                I::Gauge,
                self.engine_name().map_or_else(
                    || t("bigpicture.perf.tab.framegen"),
                    SharedString::new_static,
                ),
                self.draft.gen_plan.label(),
            ),
            Scaling => Spec::stepper(
                "ov-scale-plan",
                I::Scaling,
                t("bigpicture.perf.tab.upscaling"),
                match self.draft.scale {
                    Some(true) => "MAKO 125%".into(),
                    Some(false) => t("bigpicture.perf.native_frames"),
                    None => t("bigpicture.overlay.drawer.keep"),
                },
            ),
            Save => Spec::badge(
                "ov-save-game",
                I::Star,
                t("bigpicture.overlay.drawer.save_game"),
                t("bigpicture.overlay.drawer.next_launch"),
            ),
            Restore => Spec::plain(
                "ov-restore",
                I::RotateCcw,
                t("bigpicture.overlay.drawer.restore"),
            ),
        }
    }
    pub(super) fn edit_plan(
        &mut self,
        action: Action,
        step: isize,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        match action {
            Choose => self.set_preset(step_slice(&Preset::ALL, self.draft.preset, step), cx),
            Generation => {
                let options: &[Gen] = match self.supported_engine() {
                    Method::Mako | Method::LsfgVk => {
                        &[Gen::Keep, Gen::Off, Gen::Quality, Gen::Balanced, Gen::Speed]
                    }
                    _ => &[Gen::Keep, Gen::Off],
                };
                self.draft.gen_plan = step_slice(options, self.draft.gen_plan, step);
                if self.draft.gen_plan == Gen::Off {
                    self.draft.scale = None
                }
                self.draft.preset = Custom;
            }
            Scaling => {
                self.draft.scale =
                    step_slice(&[None, Some(false), Some(true)], self.draft.scale, step);
                self.draft.preset = Custom;
            }
            Save if activate => self.save_plan(cx),
            Restore if activate && self.restorable(cx).is_some() => {
                if let Some((previous, _)) = self.history_mut(cx).saved.take() {
                    self.mutate_drawer_game_perf(false, move |game| previous.write(game), cx);
                    self.set_preset(Custom, cx);
                    self.set_status(t("bigpicture.overlay.drawer.restored"), false, cx);
                    self.restore_focus(Some(Row::Plan(Choose)), cx);
                }
            }
            _ => return,
        }
        cx.notify()
    }

    fn save_plan(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.live.trial else { return };
        let global = irori_ui::models(cx).settings.read(cx).app.hud.clone();
        let plan = self.draft;
        let engine = self.supported_engine();
        let previous = Snapshot::read(&self.game_settings);
        self.mutate_drawer_game_perf(
            false,
            move |game| {
                game.enable_dxvk_fps_limit = draft.fps_limit.is_some();
                game.dxvk_fps_cap = draft.fps_limit.map(|n| n.to_string()).unwrap_or_default();
                game.game_hud.ensure_custom_from(&global);
                game.game_hud.mode = if draft.visible {
                    GameHudMode::Custom
                } else {
                    GameHudMode::Disabled
                };
                let profile = game.game_hud.custom_mangohud.get_or_insert_default();
                profile.fps_limit = draft.fps_limit;
                profile.no_display = !draft.visible;
                if engine != Method::Off {
                    plan.apply_generation(engine, game)
                }
            },
            cx,
        );
        let after = Snapshot::read(&self.game_settings);
        if previous != after {
            self.history_mut(cx).saved = Some((previous, after));
        }
        self.set_status(t("bigpicture.overlay.drawer.saved"), false, cx);
    }
}
