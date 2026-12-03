//! The Emulators page ([`Route::Emulators`](irori_ui::Route::Emulators)):
//! a visual platform-first showcase of every console and retro computer Irori
//! supports. Clicking any platform opens a focused launcher picker modal
//! ([`platform_dialog`]) with one-click installs, RetroArch cores, BIOS
//! checks, and ROM folder shortcuts; installed emulators, cores, and
//! RetroAchievements open in focused dialogs from the hero bar.

mod bios_dialog;
mod configure;
mod cores;
mod custom;
mod found;
mod open;
mod ops;
mod platform_dialog;
mod retro;
mod setup;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Rems, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px, relative,
    rems, rgb,
};
use irori_engines::bios::{FileState, SystemBios, SystemState};
use irori_engines::releases::{self, Release};
use irori_engines::{EngineKind, EngineManifest, EngineRef, Host, Origin, systems};
use irori_services::EngineStatus;
use irori_ui::components::{EmptyState, SystemLogo};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{card_grid, card_grid_columns, plain_tooltip, with_grid_arrows};
use crate::format;
pub use configure::open_engine_settings;
pub use custom::open_custom_engine_dialog;
pub use found::open_rom_sources_dialog;
pub use open::{OpenableEngine, open_engine, openable_engines};
use ops::{EngineOps, OpLive, core_key, engine_key, engine_ops};
pub use ops::{InstallTarget, start_install};
pub use setup::open_emulation_setup;

/// Translation keys of the built-in emulators' options.
#[cfg(test)]
pub(crate) fn option_keys() -> Vec<String> {
    configure::required_keys()
}

/// Repaint interval while installs report progress.
pub(super) const PROGRESS_TICK: Duration = Duration::from_millis(300);

/// Narrowest a platform showcase card gets before dropping a column, in rem.
/// Uncapped on wide and ultrawide displays so the grid fills the viewport proportionally.
const PLATFORM_CARD_REM: f32 = 12.5;

/// Preferred showcase order for the platform grid (most popular consoles first).
pub(super) const SHOWCASE_ORDER: &[&str] = &[
    "ps2",
    "psx",
    "ps3",
    "psp",
    "gba",
    "nds",
    "3ds",
    "n64",
    "snes",
    "gamecube",
    "wii",
    "gb",
    "gbc",
    "genesis",
    "dreamcast",
    "nes",
    "switch",
    "wiiu",
    "xbox",
    "ps4",
    "ps5",
    "psvita",
    "sms",
    "gamegear",
    "segacd",
    "pce",
    "arcade",
    "dos",
    "win3x",
    "scummvm",
    "doom",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MakerFilter {
    All,
    Sony,
    Nintendo,
    Sega,
    Microsoft,
    PcAndArcade,
    Ready,
}

impl MakerFilter {
    const ALL: [Self; 7] = [
        Self::All,
        Self::Sony,
        Self::Nintendo,
        Self::Sega,
        Self::Microsoft,
        Self::PcAndArcade,
        Self::Ready,
    ];

    fn matches(self, maker: &str, ready: bool) -> bool {
        match self {
            Self::All => true,
            Self::Sony => maker == "Sony",
            Self::Nintendo => maker == "Nintendo",
            Self::Sega => maker == "Sega",
            Self::Microsoft => maker == "Microsoft",
            Self::PcAndArcade => !matches!(maker, "Sony" | "Nintendo" | "Sega" | "Microsoft"),
            Self::Ready => ready,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::All => t("manage.emulators.filter.all"),
            Self::Sony => SharedString::new_static("Sony"),
            Self::Nintendo => SharedString::new_static("Nintendo"),
            Self::Sega => SharedString::new_static("Sega"),
            Self::Microsoft => SharedString::new_static("Microsoft"),
            Self::PcAndArcade => t("manage.emulators.filter.pc_arcade"),
            Self::Ready => t("manage.emulators.filter.installed"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::All => "maker-filter-all",
            Self::Sony => "maker-filter-sony",
            Self::Nintendo => "maker-filter-nintendo",
            Self::Sega => "maker-filter-sega",
            Self::Microsoft => "maker-filter-microsoft",
            Self::PcAndArcade => "maker-filter-pc-arcade",
            Self::Ready => "maker-filter-installed",
        }
    }
}

/// Short display title for platform cards so long console names do not clip mid-word.
fn platform_display_name(sys: &systems::System) -> SharedString {
    if sys.id == "nes" {
        SharedString::new_static("Nintendo (NES)")
    } else {
        sys.name.clone().into()
    }
}

/// Balanced logo bounding box per console artwork aspect ratio.
fn platform_logo_box(id: &str) -> (Rems, Rems) {
    match id {
        "psx" | "dreamcast" | "switch" | "xbox" | "gamegear" | "pce" | "dos" | "win3x"
        | "scummvm" => (rems(5.5), rems(3.75)),
        "ps2" | "ps3" | "ps4" | "ps5" | "psp" | "psvita" | "gba" | "nds" | "3ds" | "n64"
        | "snes" | "gamecube" | "gb" | "gbc" | "genesis" | "nes" | "wiiu" | "sms" | "segacd"
        | "arcade" | "doom" => (rems(10.0), rems(3.5)),
        _ => (rems(8.25), rems(3.75)),
    }
}

/// Whether `manifest` can be installed in one click on `host`.
pub(crate) fn can_install_engine(manifest: &EngineManifest, host: Host, has_flatpak: bool) -> bool {
    manifest.downloadable_on(host) || manifest.installable_via_flatpak(host, has_flatpak)
}

/// Only systems with games in the library raise missing-emulator or BIOS alerts.
pub(crate) fn system_needs_attention(game_count: usize, ready: bool, bios_warn: bool) -> bool {
    game_count > 0 && (!ready || bios_warn)
}

/// Parse a `#rrggbb` colour from `systems.json` into `Hsla`.
fn parse_hex_color(hex: &str) -> Option<Hsla> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(value).into())
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(super) fn row_between() -> gpui_kit::Div {
    h_flex()
        .w_full()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
}

pub(super) fn install_engine_target(id: String) -> InstallTarget {
    InstallTarget::Engine {
        id,
        release: None,
        make_default: true,
    }
}

/// Start a one-click install for `choice` (engine, RetroArch core, or both).
pub(super) fn install_choice(choice: &EngineRef, engine_installed: bool, cx: &mut App) {
    if !engine_installed {
        start_install(install_engine_target(choice.engine.clone()), cx);
    }
    if let Some(core) = choice.core.as_deref() {
        start_install(
            InstallTarget::Core {
                id: core.to_string(),
            },
            cx,
        );
    }
}

pub(super) fn system_monogram(short: &str, fixed_width: bool, cx: &App) -> gpui_kit::Div {
    let t = cx.theme();
    div()
        .when(fixed_width, |d| {
            d.w(rems(3.25)).py_0p5().flex().justify_center()
        })
        .when(!fixed_width, |d| d.px_2().py_1())
        .rounded(t.radius)
        .bg(t.secondary)
        .border_1()
        .border_color(t.border)
        .text_xs()
        .font_bold()
        .flex_shrink_0()
        .child(short.to_string())
}

/// The display name of an engine choice: the engine, or "RetroArch · Core".
pub fn choice_name(choice: &EngineRef) -> String {
    let Some(m) = irori_engines::engine(&choice.engine) else {
        return choice.to_string();
    };
    match choice.core.as_deref() {
        Some(core) => format!(
            "{} · {}",
            m.name,
            m.core(core).map_or(core, |c| c.name.as_str())
        ),
        None => m.name.clone(),
    }
}

/// Unified platform showcase view for the Emulators route.
pub struct EmulatorsView {
    statuses: Option<Vec<EngineStatus>>,
    bios: HashMap<String, SystemBios>,
    counts: BTreeMap<String, usize>,
    releases: HashMap<String, Vec<Release>>,
    maker_filter: MakerFilter,
    attention_only: bool,
    grid_width: Rc<Cell<Pixels>>,
    card_handles: Vec<FocusHandle>,
    search: Entity<InputState>,
    ops: Entity<EngineOps>,
    retro: Entity<retro::RetroView>,
    seen_revision: u64,
    ticking: bool,
    placeholder_language: String,
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EmulatorsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::i18n::register();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("manage.emulators.search")));
        let ops = engine_ops(cx);
        let settings = models(cx).settings.clone();
        let openable = open::openable(cx);
        let retro = cx.new(|cx| retro::RetroView::new(window, cx));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_in(&ops, window, |this, ops, window, cx| {
                let revision = ops.read(cx).revision;
                if revision != this.seen_revision {
                    this.seen_revision = revision;
                    this.load(window, cx);
                }
                this.ensure_ticker(window, cx);
                cx.notify();
            }),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load(window, cx)
            }),
            cx.observe(&models(cx).library.clone(), |this, _, cx| {
                this.counts = backend(cx).emulated_counts();
                cx.notify();
            }),
            cx.observe(&openable, |_, _, cx| cx.notify()),
            cx.observe(&retro, |_, _, cx| cx.notify()),
        ];
        let seen_revision = ops.read(cx).revision;
        let mut this = Self {
            statuses: None,
            bios: HashMap::new(),
            counts: BTreeMap::new(),
            releases: HashMap::new(),
            maker_filter: MakerFilter::All,
            attention_only: false,
            grid_width: Rc::new(Cell::new(px(0.))),
            card_handles: Vec::new(),
            search,
            ops,
            retro,
            seen_revision,
            ticking: false,
            placeholder_language: irori_ui::i18n::language(),
            _ticker: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this.load_releases(window, cx);
        this.ensure_ticker(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.counts = b.emulated_counts();
        let task = irori_ui::run(cx, async move {
            let statuses = b.engine_statuses().await;
            let bios = b.bios_statuses().await;
            Ok((statuses, bios))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                open::remember(&statuses, cx);
                this.retro.update(cx, |r, cx| r.set_engines(&statuses, cx));
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                cx.notify();
            });
        })
        .detach();
    }

    fn load_releases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = Host::current();
        let ids: Vec<String> = irori_engines::engines()
            .iter()
            .filter(|m| m.downloadable_on(host))
            .map(|m| m.id.clone())
            .collect();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut out = Vec::new();
            for id in ids {
                if let Ok(list) = b.engine_releases(&id, false).await {
                    out.push((id, list));
                }
            }
            Ok(out)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(lists) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                for (id, list) in lists {
                    this.releases.insert(id, list);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking || self.ops.read(cx).running.is_empty() {
            return;
        }
        self.ticking = true;
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let Ok(running) = this.update(cx, |this, cx| {
                    cx.notify();
                    !this.ops.read(cx).running.is_empty()
                }) else {
                    return;
                };
                if !running {
                    let _ = this.update(cx, |this, _| this.ticking = false);
                    return;
                }
            }
        }));
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn latest_update(&self, status: &EngineStatus) -> Option<Release> {
        latest_update(&self.releases, status)
    }

    /// Standing of one console: (game count, active/recommended launcher, ready, bios warning).
    fn system_standing(
        &self,
        sys_id: &str,
        statuses: &[EngineStatus],
        cx: &App,
    ) -> (usize, Option<EngineRef>, bool, bool) {
        let count = self.counts.get(sys_id).copied().unwrap_or(0);
        let chosen = backend(cx).system_engine(sys_id, statuses);
        let ready = irori_engines::choices_for(sys_id)
            .iter()
            .chain(chosen.iter())
            .any(|c| {
                statuses.iter().any(|st| {
                    st.manifest.id == c.engine
                        && st.is_installed()
                        && c.core.as_deref().is_none_or(|core| st.has_core(core))
                })
            });
        let bios_warn = self
            .bios
            .get(sys_id)
            .is_some_and(|b| matches!(b.state, SystemState::Missing | SystemState::Unrecognized));
        (count, chosen, ready, bios_warn)
    }

    /// Active download progress (0..=100) if any engine or core for `sys_id` is installing.
    fn system_download_percent(&self, sys_id: &str, cx: &App) -> Option<f32> {
        let ops = self.ops.read(cx);
        if ops.running.is_empty() {
            return None;
        }
        for c in irori_engines::choices_for(sys_id) {
            if let Some(core) = c.core.as_deref()
                && let Some(op) = ops.running.get(&core_key(core))
            {
                return Some(op.snapshot().progress.and_then(|p| p.percent).unwrap_or(0.));
            }
            if let Some(op) = ops.running.get(&engine_key(&c.engine)) {
                return Some(op.snapshot().progress.and_then(|p| p.percent).unwrap_or(0.));
            }
        }
        None
    }

    /// Whether any installed standalone emulator for `sys_id` has a newer managed release.
    fn system_has_update(&self, sys_id: &str, statuses: &[EngineStatus]) -> bool {
        irori_engines::choices_for(sys_id).iter().any(|c| {
            c.core.is_none()
                && statuses.iter().any(|st| {
                    st.manifest.id == c.engine
                        && st.is_installed()
                        && self.latest_update(st).is_some()
                })
        })
    }

    /// Start parallel updates for every outdated managed emulator.
    fn update_all_engines(&self, cx: &mut Context<Self>) {
        let Some(statuses) = &self.statuses else {
            return;
        };
        for st in statuses {
            if let Some(rel) = self.latest_update(st) {
                start_install(
                    InstallTarget::Engine {
                        id: st.manifest.id.clone(),
                        release: Some(rel),
                        make_default: true,
                    },
                    cx,
                );
            }
        }
    }

    fn ordered_systems(
        &self,
        statuses: &[EngineStatus],
        cx: &App,
    ) -> Vec<&'static systems::System> {
        let mut all: Vec<&'static systems::System> = systems::all().iter().collect();
        all.sort_by_key(|sys| {
            let (count, _, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
            let needs_att = system_needs_attention(count, ready, bios_warn);
            let showcase_ix = SHOWCASE_ORDER
                .iter()
                .position(|id| *id == sys.id)
                .unwrap_or(usize::MAX);
            (!needs_att, showcase_ix)
        });
        all
    }

    fn render_platform_card(
        &self,
        sys: &'static systems::System,
        statuses: &[EngineStatus],
        handle: FocusHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, radius, bg, group_box, primary, muted, foreground, secondary, info) = (
            theme.border,
            theme.radius_lg,
            theme.background,
            theme.group_box,
            theme.primary,
            theme.muted_foreground,
            theme.foreground,
            theme.secondary,
            theme.info,
        );
        let (games, chosen, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
        let needs_att = system_needs_attention(games, ready, bios_warn);
        let has_update = ready && self.system_has_update(&sys.id, statuses);
        let dl_pct = self.system_download_percent(&sys.id, cx);
        let choices = irori_engines::choices_for(&sys.id);
        let all_experimental = !choices.is_empty()
            && choices.iter().all(|c| {
                statuses
                    .iter()
                    .find(|s| s.manifest.id == c.engine)
                    .is_some_and(|s| s.manifest.experimental)
            });

        let accent = parse_hex_color(&sys.colors[0]).unwrap_or(primary);
        let stage_tint = accent.opacity(0.11);
        let top_bar = accent.opacity(0.8);

        let mut badges: Vec<AnyElement> = Vec::new();
        if let Some(pct) = dl_pct {
            badges.push(
                Tag::primary()
                    .xsmall()
                    .child(t_args(
                        "manage.emulators.progress.percent",
                        &[("percent", &format!("{pct:.0}"))],
                    ))
                    .into_any_element(),
            );
        } else {
            if has_update {
                badges.push(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(theme.radius)
                        .bg(info.opacity(0.14))
                        .border_1()
                        .border_color(info.opacity(0.36))
                        .text_xs()
                        .font_semibold()
                        .text_color(info)
                        .child(t("manage.emulators.platform.update"))
                        .into_any_element(),
                );
            }
            if needs_att {
                let att_label = if bios_warn && ready {
                    t("manage.emulators.platform.missing_bios")
                } else {
                    t("manage.emulators.systems.needs_emulator")
                };
                badges.push(Tag::warning().xsmall().child(att_label).into_any_element());
            } else if ready {
                badges.push(
                    Tag::success()
                        .xsmall()
                        .child(t("manage.emulators.tag.installed"))
                        .into_any_element(),
                );
            } else if all_experimental {
                badges.push(
                    Tag::secondary()
                        .xsmall()
                        .child(t("manage.emulators.tag.experimental"))
                        .into_any_element(),
                );
            }
        }

        let subtitle = if let Some(pct) = dl_pct {
            t_args(
                "manage.emulators.platform.downloading",
                &[("percent", &format!("{pct:.0}"))],
            )
            .to_string()
        } else {
            let lead = chosen
                .as_ref()
                .or_else(|| choices.first())
                .map(choice_name)
                .unwrap_or_default();
            let extra = choices.len().saturating_sub(1);
            let base = if extra > 0 && !lead.is_empty() {
                format!("{lead} +{extra}")
            } else {
                lead
            };
            if games > 0 && !base.is_empty() {
                format!("{base} · {}", games_label(games))
            } else if games > 0 {
                games_label(games).to_string()
            } else {
                base
            }
        };

        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();
        let quick_install: Option<(EngineRef, bool)> = (!ready && dl_pct.is_none())
            .then(|| {
                let choice = choices.first()?;
                let st = statuses.iter().find(|s| s.manifest.id == choice.engine)?;
                let can_dl = can_install_engine(&st.manifest, host, has_fp)
                    || (choice.core.is_some() && st.is_installed());
                can_dl.then(|| (choice.clone(), st.is_installed()))
            })
            .flatten();

        let (logo_w, logo_h) = platform_logo_box(&sys.id);
        let logo = SystemLogo::of(&sys.id, logo_w, logo_h)
            .map(|l| l.into_any_element())
            .unwrap_or_else(|| system_monogram(&sys.short, false, cx).into_any_element());

        let sys_id = sys.id.clone();
        let selector = format!("platform-card-{}", sys.id);
        let click_id = sys.id.clone();

        let trailing_action: AnyElement = if needs_att && bios_warn && ready {
            let bios_sel = format!("card-bios-{}", sys.id);
            Button::new(ElementId::Name(format!("card-bios-{}", sys.id).into()))
                .debug_selector(move || bios_sel.clone())
                .outline()
                .xsmall()
                .icon(IconName::Cpu)
                .label(t("manage.emulators.card.bios"))
                .on_click(|_, window, cx| {
                    cx.stop_propagation();
                    bios_dialog::open_bios_dialog(window, cx);
                })
                .into_any_element()
        } else if let Some((choice, eng_inst)) = quick_install {
            let install_sel = format!("card-install-{}", sys.id);
            let default_sys = sys.id.clone();
            let btn = Button::new(ElementId::Name(format!("card-install-{}", sys.id).into()))
                .debug_selector(move || install_sel.clone())
                .xsmall()
                .icon(IconName::Download)
                .label(t("manage.emulators.install"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    install_choice(&choice, eng_inst, cx);
                    let b = backend(cx);
                    let sys_id = default_sys.clone();
                    let chosen = choice.clone();
                    let worker = b.clone();
                    drop(
                        worker.spawn_blocking(move || b.set_system_engine(&sys_id, Some(&chosen))),
                    );
                    this.ensure_ticker(window, cx);
                }));
            if needs_att {
                btn.primary().into_any_element()
            } else {
                btn.outline().into_any_element()
            }
        } else {
            Icon::new(IconName::ChevronRight)
                .xsmall()
                .text_color(muted)
                .flex_shrink_0()
                .into_any_element()
        };

        v_flex()
            .id(ElementId::Name(format!("platform-card-{sys_id}").into()))
            .debug_selector(move || selector.clone())
            .track_focus(&handle)
            .cursor_pointer()
            .overflow_hidden()
            .rounded(radius)
            .bg(group_box)
            .border_1()
            .border_color(if needs_att {
                primary.opacity(0.6)
            } else {
                border
            })
            .hover(move |s| s.border_color(primary).bg(secondary))
            .on_click(move |_, window, cx| {
                platform_dialog::open_platform_dialog(click_id.clone(), window, cx);
            })
            .child(div().w_full().h(px(2.)).bg(top_bar))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(7.0))
                    .px_4()
                    .py_3()
                    .bg(stage_tint)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(logo)
                    .when(!badges.is_empty(), |stage| {
                        stage.child(
                            h_flex()
                                .absolute()
                                .top_2()
                                .right_2()
                                .gap_1()
                                .items_center()
                                .children(badges),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .gap_2()
                    .bg(bg.opacity(0.65))
                    .border_t(px(1.))
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(foreground)
                                    .truncate()
                                    .child(platform_display_name(sys)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if dl_pct.is_some() { primary } else { muted })
                                    .when(dl_pct.is_some(), |d| d.font_medium())
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(div().flex_shrink_0().child(trailing_action)),
            )
            .when_some(dl_pct, |card, pct| {
                card.child(
                    div().w_full().h(px(3.)).bg(secondary).child(
                        div()
                            .h_full()
                            .w(relative((pct / 100.).clamp(0.05, 1.0)))
                            .bg(primary),
                    ),
                )
            })
            .into_any_element()
    }
}

impl Render for EmulatorsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = irori_ui::i18n::language();
        if language != self.placeholder_language {
            self.placeholder_language = language;
            let placeholder = t("manage.emulators.search");
            self.search
                .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        }

        let theme = cx.theme();
        let (
            border,
            radius_lg,
            radius,
            group_box,
            secondary,
            primary,
            primary_fg,
            muted,
            success,
            warning,
            info,
        ) = (
            theme.border,
            theme.radius_lg,
            theme.radius,
            theme.group_box,
            theme.secondary,
            theme.primary,
            theme.primary_foreground,
            theme.muted_foreground,
            theme.success,
            theme.warning,
            theme.info,
        );

        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();
        let installed_engines = self
            .statuses
            .as_ref()
            .map_or(0, |s| s.iter().filter(|st| st.is_installed()).count());
        let updates_count = self.statuses.as_ref().map_or(0, |s| {
            s.iter()
                .filter(|st| self.latest_update(st).is_some())
                .count()
        });
        let (ra_cores_installed, ra_cores_total) = self
            .statuses
            .as_ref()
            .and_then(|list| {
                list.iter()
                    .find(|s| s.manifest.kind == EngineKind::Retroarch)
            })
            .map(|ra| {
                let inst = ra
                    .manifest
                    .cores
                    .iter()
                    .filter(|c| ra.has_core(&c.id))
                    .count();
                (inst, ra.manifest.cores.len())
            })
            .unwrap_or_else(|| {
                let total = irori_engines::engine("retroarch").map_or(0, |m| m.cores.len());
                (0, total)
            });

        let ready_systems = self.statuses.as_ref().map_or(0, |statuses| {
            systems::all()
                .iter()
                .filter(|sys| self.system_standing(&sys.id, statuses, cx).2)
                .count()
        });
        let (mut missing_emulators, mut missing_bios_count, mut systems_attention) =
            (Vec::<(EngineRef, bool)>::new(), 0usize, 0usize);
        if let Some(statuses) = self.statuses.as_ref() {
            for sys in systems::all() {
                let (count, chosen, ready, bios_warn) = self.system_standing(&sys.id, statuses, cx);
                if system_needs_attention(count, ready, bios_warn) {
                    systems_attention += 1;
                }
                if count > 0 && bios_warn {
                    missing_bios_count += 1;
                }
                if count > 0
                    && !ready
                    && self.system_download_percent(&sys.id, cx).is_none()
                    && let Some(choice) =
                        chosen.or_else(|| irori_engines::choices_for(&sys.id).into_iter().next())
                    && let Some(st) = statuses.iter().find(|s| s.manifest.id == choice.engine)
                    && (can_install_engine(&st.manifest, host, has_fp)
                        || (choice.core.is_some() && st.is_installed()))
                    && !missing_emulators.iter().any(|(c, _)| c == &choice)
                {
                    missing_emulators.push((choice, st.is_installed()));
                }
            }
        }
        let compact_hero = installed_engines > 0;
        let retro_connected = self.retro.read(cx).account().is_some();
        let retro_entity = self.retro.clone();
        let app = backend(cx).settings.app();
        let bios_folder = app.bios_folder.clone();
        let system_bios_count = app
            .system_bios_folders
            .values()
            .filter(|v| !v.trim().is_empty())
            .count();
        let has_bios_folder = !bios_folder.trim().is_empty() || system_bios_count > 0;
        let bios_tip: SharedString = if !bios_folder.trim().is_empty() {
            bios_folder.clone().into()
        } else if system_bios_count > 0 {
            t_args(
                "manage.emulators.bios.configured_count",
                &[("count", &system_bios_count.to_string())],
            )
        } else {
            t("manage.emulators.bios.description")
        };
        let bios_open_path =
            (!bios_folder.trim().is_empty()).then(|| std::path::PathBuf::from(&bios_folder));

        // Adaptive Hero: full onboarding banner on first use, compact 1-line bar once configured.
        let hero = v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(radius_lg)
            .bg(group_box)
            .border_1()
            .border_color(border)
            .when(!compact_hero, |h| {
                h.child(div().w_full().h(px(2.)).bg(primary.opacity(0.85)))
            })
            .child(
                h_flex()
                    .w_full()
                    .when(compact_hero, |r| r.px_4().py_3())
                    .when(!compact_hero, |r| r.p_5())
                    .gap_4()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(16.))
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .size(if compact_hero { rems(2.25) } else { rems(3.0) })
                                    .rounded(radius)
                                    .bg(primary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(
                                        Icon::new(IconName::Gamepad2)
                                            .size(if compact_hero { rems(1.1) } else { rems(1.4) })
                                            .text_color(primary_fg),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .when(!compact_hero, |col| {
                                        col.child(
                                            div()
                                                .text_xs()
                                                .font_bold()
                                                .text_color(primary)
                                                .child(t("manage.emulators.hero.eyebrow")),
                                        )
                                    })
                                    .child(
                                        div()
                                            .when(compact_hero, |d| d.text_lg())
                                            .when(!compact_hero, |d| d.text_xl())
                                            .font_bold()
                                            .child(t("manage.emulators.title")),
                                    )
                                    .when(!compact_hero, |col| {
                                        col.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(t("manage.emulators.description")),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .items_center()
                            .when(updates_count > 0, |row| {
                                row.child(
                                    Button::new("emulators-update-all")
                                        .debug_selector(|| "emulators-update-all".into())
                                        .small()
                                        .icon(IconName::RefreshCw)
                                        .bg(info.opacity(0.14))
                                        .border_1()
                                        .border_color(info.opacity(0.38))
                                        .text_color(info)
                                        .label(t_args(
                                            "manage.emulators.hero.update_all",
                                            &[("count", &updates_count.to_string())],
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_all_engines(cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("setup-emulation")
                                    .debug_selector(|| "setup-emulation".into())
                                    .primary()
                                    .small()
                                    .icon(IconName::FolderPlus)
                                    .label(t("manage.setup.open"))
                                    .on_click(|_, window, cx| open_emulation_setup(window, cx)),
                            )
                            .child(
                                Button::new("emulators-bios-btn")
                                    .debug_selector(|| "emulators-bios-btn".into())
                                    .outline()
                                    .small()
                                    .icon(IconName::Cpu)
                                    .tooltip(bios_tip)
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(t("manage.emulators.bios.button"))
                                            .when(
                                                missing_bios_count > 0 || has_bios_folder,
                                                |row| {
                                                    row.child(
                                                        div().size(rems(0.45)).rounded_full().bg(
                                                            if missing_bios_count > 0 {
                                                                warning
                                                            } else {
                                                                success
                                                            },
                                                        ),
                                                    )
                                                },
                                            ),
                                    )
                                    .on_click(|_, window, cx| {
                                        bios_dialog::open_bios_dialog(window, cx)
                                    }),
                            )
                            .child(
                                Button::new("emulators-achievements-btn")
                                    .debug_selector(|| "emulators-achievements-btn".into())
                                    .outline()
                                    .small()
                                    .icon(IconName::Trophy)
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(t("manage.emulators.tab.achievements"))
                                            .when(retro_connected, |row| {
                                                row.child(
                                                    div()
                                                        .size(rems(0.45))
                                                        .rounded_full()
                                                        .bg(success),
                                                )
                                            }),
                                    )
                                    .on_click(move |_, window, cx| {
                                        retro::open_retro_dialog(retro_entity.clone(), window, cx)
                                    }),
                            )
                            .child(
                                Button::new("emulators-more-btn")
                                    .debug_selector(|| "emulators-more-btn".into())
                                    .outline()
                                    .small()
                                    .compact()
                                    .icon(IconName::Ellipsis)
                                    .accessibility_label(t("manage.emulators.more"))
                                    .dropdown_menu(move |menu, _, _| {
                                        let menu = menu
                                            .item(
                                                PopupMenuItem::new(t_args(
                                                    "manage.emulators.cores.button",
                                                    &[
                                                        (
                                                            "installed",
                                                            &ra_cores_installed.to_string(),
                                                        ),
                                                        ("total", &ra_cores_total.to_string()),
                                                    ],
                                                ))
                                                .icon(IconName::Layers)
                                                .on_click(|_, window, cx| {
                                                    cores::open_cores_dialog(window, cx)
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new(t(
                                                    "manage.emulators.systems.find_roms",
                                                ))
                                                .icon(IconName::FolderSearch)
                                                .on_click(|_, window, cx| {
                                                    found::open_rom_sources_dialog(window, cx)
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new(t(
                                                    "manage.emulators.custom.add",
                                                ))
                                                .icon(IconName::Plus)
                                                .on_click(|_, window, cx| {
                                                    open_custom_engine_dialog(None, window, cx)
                                                }),
                                            );
                                        if let Some(bios_dir) = bios_open_path.clone() {
                                            menu.item(
                                                PopupMenuItem::new(t(
                                                    "manage.emulators.bios.open_folder",
                                                ))
                                                .icon(IconName::FolderOpen)
                                                .on_click(move |_, _, cx| {
                                                    cx.reveal_path(&bios_dir)
                                                }),
                                            )
                                        } else {
                                            menu
                                        }
                                    }),
                            ),
                    ),
            );

        // Actionable attention strip when library games need emulators or BIOS files.
        let attention_strip: Option<AnyElement> = if !missing_emulators.is_empty()
            || missing_bios_count > 0
        {
            let mut parts: Vec<String> = Vec::new();
            let emu_n = missing_emulators.len();
            if emu_n == 1 {
                parts.push(t("manage.emulators.attention.missing_emulators_one").to_string());
            } else if emu_n > 1 {
                parts.push(
                    t_args(
                        "manage.emulators.attention.missing_emulators_other",
                        &[("count", &emu_n.to_string())],
                    )
                    .to_string(),
                );
            }
            if missing_bios_count == 1 {
                parts.push(t("manage.emulators.attention.missing_bios_one").to_string());
            } else if missing_bios_count > 1 {
                parts.push(
                    t_args(
                        "manage.emulators.attention.missing_bios_other",
                        &[("count", &missing_bios_count.to_string())],
                    )
                    .to_string(),
                );
            }
            let to_install = missing_emulators;
            Some(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .rounded(radius_lg)
                    .bg(warning.opacity(0.12))
                    .border_1()
                    .border_color(warning.opacity(0.35))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(16.))
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .small()
                                    .text_color(warning),
                            )
                            .child(div().text_xs().font_medium().child(parts.join(" · "))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .when(!to_install.is_empty(), |row| {
                                let count = to_install.len();
                                row.child(
                                    Button::new("emulators-install-missing")
                                        .primary()
                                        .small()
                                        .icon(IconName::Download)
                                        .label(t_args(
                                            "manage.emulators.attention.install_missing",
                                            &[("count", &count.to_string())],
                                        ))
                                        .on_click(move |_, _, cx| {
                                            for (choice, eng_inst) in &to_install {
                                                install_choice(choice, *eng_inst, cx);
                                            }
                                        }),
                                )
                            })
                            .when(missing_bios_count > 0, |row| {
                                row.child(
                                    Button::new("emulators-choose-bios-strip")
                                        .outline()
                                        .small()
                                        .icon(IconName::FolderOpen)
                                        .label(t("manage.emulators.bios.choose"))
                                        .on_click(|_, w, cx| bios_dialog::open_bios_dialog(w, cx)),
                                )
                            }),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        // Unified Search & Manufacturer Filter Bar
        let filter_bar = h_flex()
            .w_full()
            .p_2p5()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .rounded(radius_lg)
            .bg(group_box)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(rems(13.))
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(13.))
                            .max_w(rems(22.))
                            .debug_selector(|| "emulators-search".into())
                            .child(Input::new(&self.search).small()),
                    )
                    .when(systems_attention > 0, |row| {
                        let active = self.attention_only;
                        let count_s = systems_attention.to_string();
                        let label = if systems_attention == 1 {
                            t("manage.emulators.attention_one")
                        } else {
                            t_args("manage.emulators.attention_other", &[("count", &count_s)])
                        };
                        row.child(
                            Button::new("systems-attention-badge")
                                .debug_selector(|| "systems-attention-badge".into())
                                .small()
                                .icon(IconName::TriangleAlert)
                                .label(label)
                                .map(|b| if active { b.primary() } else { b.outline() })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.attention_only = !this.attention_only;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(h_flex().gap_1p5().flex_wrap().items_center().children(
                MakerFilter::ALL.into_iter().map(|filter| {
                    let active = self.maker_filter == filter && !self.attention_only;
                    let show_count = filter == MakerFilter::Ready;
                    div()
                        .id(ElementId::Name(filter.id().into()))
                        .debug_selector(move || filter.id().into())
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded(radius)
                        .border_1()
                        .text_xs()
                        .when(active, |d| {
                            d.bg(primary.opacity(0.14))
                                .border_color(primary.opacity(0.45))
                                .text_color(primary)
                                .font_semibold()
                        })
                        .when(!active, |d| {
                            d.border_color(gpui_kit::transparent_black())
                                .text_color(muted)
                                .font_medium()
                                .hover(move |s| s.bg(secondary))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.maker_filter = filter;
                            this.attention_only = false;
                            cx.notify();
                        }))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(filter.label())
                                .when(show_count, |r| {
                                    r.child(
                                        div()
                                            .px_1p5()
                                            .rounded_full()
                                            .text_xs()
                                            .font_semibold()
                                            .bg(if active { primary } else { secondary })
                                            .text_color(if active { primary_fg } else { muted })
                                            .child(ready_systems.to_string()),
                                    )
                                }),
                        )
                }),
            ));

        // Platform Showcase Grid (splits into Your platforms + All platforms when configured)
        let grid_body: AnyElement = match self.statuses.as_ref() {
            None => h_flex()
                .w_full()
                .py_12()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            Some(statuses) => {
                let query = self.query(cx);
                let visible: Vec<&'static systems::System> = self
                    .ordered_systems(statuses, cx)
                    .into_iter()
                    .filter(|sys| {
                        let (games, _, ready, bios_warn) =
                            self.system_standing(&sys.id, statuses, cx);
                        if self.attention_only && !system_needs_attention(games, ready, bios_warn) {
                            return false;
                        }
                        if !self.attention_only && !self.maker_filter.matches(&sys.maker, ready) {
                            return false;
                        }
                        if query.is_empty() {
                            return true;
                        }
                        sys.name.to_lowercase().contains(&query)
                            || sys.short.to_lowercase().contains(&query)
                            || sys.maker.to_lowercase().contains(&query)
                            || irori_engines::choices_for(&sys.id)
                                .iter()
                                .any(|c| choice_name(c).to_lowercase().contains(&query))
                    })
                    .collect();

                if visible.is_empty() {
                    EmptyState::new(IconName::SearchX, t("manage.emulators.platform.empty"))
                        .into_any_element()
                } else {
                    let should_split = self.maker_filter == MakerFilter::All
                        && !self.attention_only
                        && query.is_empty();
                    let (yours, rest): (
                        Vec<&'static systems::System>,
                        Vec<&'static systems::System>,
                    ) = if should_split {
                        visible.iter().copied().partition(|sys| {
                            let (games, _, ready, _) = self.system_standing(&sys.id, statuses, cx);
                            ready
                                || games > 0
                                || self.system_download_percent(&sys.id, cx).is_some()
                        })
                    } else {
                        (Vec::new(), visible)
                    };

                    let total_cards = yours.len() + rest.len();
                    self.card_handles
                        .resize_with(total_cards, || cx.focus_handle());
                    let cols =
                        card_grid_columns(&self.grid_width, PLATFORM_CARD_REM, u16::MAX, window);

                    if !yours.is_empty() && !rest.is_empty() {
                        let yours_handles = self.card_handles[..yours.len()].to_vec();
                        let rest_handles = self.card_handles[yours.len()..].to_vec();
                        let yours_cards: Vec<AnyElement> = yours
                            .iter()
                            .zip(yours_handles.iter().cloned())
                            .map(|(sys, h)| self.render_platform_card(sys, statuses, h, cx))
                            .collect();
                        let rest_cards: Vec<AnyElement> = rest
                            .iter()
                            .zip(rest_handles.iter().cloned())
                            .map(|(sys, h)| self.render_platform_card(sys, statuses, h, cx))
                            .collect();
                        let yours_grid = with_grid_arrows(
                            card_grid(&self.grid_width, PLATFORM_CARD_REM, yours_cards, window),
                            yours_handles,
                            cols,
                            false,
                        );
                        let rest_grid = with_grid_arrows(
                            card_grid(&self.grid_width, PLATFORM_CARD_REM, rest_cards, window),
                            rest_handles,
                            cols,
                            false,
                        );
                        v_flex()
                            .w_full()
                            .gap_6()
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_3()
                                    .child(div().text_xs().font_bold().text_color(muted).child(
                                        t_args(
                                            "manage.emulators.section.yours",
                                            &[("count", &yours.len().to_string())],
                                        ),
                                    ))
                                    .child(yours_grid),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_3()
                                    .child(div().text_xs().font_bold().text_color(muted).child(
                                        t_args(
                                            "manage.emulators.section.all",
                                            &[("count", &rest.len().to_string())],
                                        ),
                                    ))
                                    .child(rest_grid),
                            )
                            .into_any_element()
                    } else {
                        let all_sys = if !yours.is_empty() { yours } else { rest };
                        let handles = self.card_handles[..all_sys.len()].to_vec();
                        let cards: Vec<AnyElement> = all_sys
                            .into_iter()
                            .zip(handles.iter().cloned())
                            .map(|(sys, h)| self.render_platform_card(sys, statuses, h, cx))
                            .collect();
                        let grid = card_grid(&self.grid_width, PLATFORM_CARD_REM, cards, window);
                        with_grid_arrows(grid, handles, cols, false).into_any_element()
                    }
                }
            }
        };

        v_flex()
            .id("emulators-page")
            .size_full()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .id("emulators-content")
                    .debug_selector(|| "emulators-content".into())
                    .w_full()
                    .px_6()
                    .py_6()
                    .gap_4()
                    .child(hero)
                    .when_some(attention_strip, |col, strip| col.child(strip))
                    .child(filter_bar)
                    .child(grid_body),
            )
    }
}

pub(super) fn latest_update(
    releases_map: &HashMap<String, Vec<Release>>,
    status: &EngineStatus,
) -> Option<Release> {
    let newest = releases_map.get(&status.manifest.id)?.first()?.clone();
    status
        .newest_managed()
        .is_some_and(|have| {
            releases::compare_versions(&newest.version, have) == std::cmp::Ordering::Greater
        })
        .then_some(newest)
}

pub(super) fn single_install_meta(status: &EngineStatus) -> Option<String> {
    let i = status.default_installation()?;
    Some(match i.origin {
        Origin::Managed => {
            let ver = t_args(
                "manage.emulators.origin.managed",
                &[("version", i.version.as_deref().unwrap_or("?"))],
            );
            let detail = match format::size(i.size) {
                Some(size) => t_args("manage.emulators.origin.managed_detail", &[("size", &size)]),
                None => t("manage.emulators.origin.managed_plain"),
            };
            format!("{ver} · {detail}")
        }
        Origin::Flatpak => t("manage.emulators.origin.flatpak").to_string(),
        Origin::System | Origin::Windows => t("manage.emulators.origin.system").to_string(),
        Origin::App => t("manage.emulators.origin.app").to_string(),
        Origin::Custom => t("manage.emulators.origin.custom").to_string(),
    })
}

pub(super) fn preview_names(names: &[String], max: usize) -> String {
    let shown: Vec<&str> = names.iter().take(max).map(String::as_str).collect();
    let extra = names.len().saturating_sub(shown.len());
    if extra > 0 {
        format!("{} +{extra}", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

pub(super) fn cheevos_badge(engine_id: &str, cx: &App) -> AnyElement {
    let tip = t("manage.emulators.cheevos_tooltip");
    div()
        .id(ElementId::Name(format!("cheevos-tip-{engine_id}").into()))
        .p_1()
        .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
        .child(
            Icon::new(IconName::Trophy)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

pub(super) fn games_label(count: usize) -> SharedString {
    if count == 1 {
        t("manage.emulators.system.games_one")
    } else {
        t_args(
            "manage.emulators.system.games_other",
            &[("count", &count.to_string())],
        )
    }
}

fn bios_files(status: &SystemBios, state: FileState) -> Vec<String> {
    status
        .files
        .iter()
        .filter(|f| f.state == state)
        .map(|f| match &f.region {
            Some(r) => format!("{} ({r})", f.name),
            None => f.name.clone(),
        })
        .collect()
}

/// The BIOS line of a system: whether it is a warning, and its text.
/// `None` for systems that need no BIOS.
pub(crate) fn bios_line(status: &SystemBios) -> Option<(bool, SharedString)> {
    if status.files.is_empty() {
        return None;
    }
    let names = |state: FileState| bios_files(status, state).join(", ");
    Some(match status.state {
        SystemState::Ready => (false, t("manage.emulators.bios.ready")),
        SystemState::Unrecognized => (
            true,
            t_args(
                "manage.emulators.bios.unrecognized",
                &[("files", &names(FileState::Unrecognized))],
            ),
        ),
        SystemState::Missing => (
            true,
            t_args(
                "manage.emulators.bios.missing",
                &[("files", &names(FileState::Missing))],
            ),
        ),
        SystemState::Optional => (
            false,
            t_args(
                "manage.emulators.bios.optional",
                &[("files", &names(FileState::Missing))],
            ),
        ),
    })
}

pub(super) fn render_op(live: &OpLive, cx: &App) -> gpui_kit::Div {
    let progress = live.progress.unwrap_or_default();
    let unpacking = live.step.as_deref() == Some("Unpacking");
    let detail = if unpacking {
        t("manage.emulators.progress.unpacking").to_string()
    } else {
        [
            progress.percent.map(|p| {
                t_args(
                    "manage.emulators.progress.percent",
                    &[("percent", &format!("{p:.0}"))],
                )
                .to_string()
            }),
            Some(format::rate(progress.download_speed)).filter(|s| s != "—"),
            progress.eta_secs.filter(|e| *e > 0).map(|e| {
                t_args(
                    "manage.emulators.progress.time_left",
                    &[("time", &format::eta(Some(e)))],
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    };
    v_flex()
        .w(rems(11.))
        .flex_shrink_0()
        .gap_1()
        .child(
            Progress::new("engine-progress")
                .value(progress.percent.unwrap_or(0.0))
                .loading(unpacking || progress.percent.is_none()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .truncate()
                .child(if detail.is_empty() {
                    t("manage.emulators.progress.starting").to_string()
                } else {
                    detail
                }),
        )
}

pub(super) fn custom_definition(
    status: &EngineStatus,
) -> (String, irori_engines::custom::CustomEngine) {
    let m = &status.manifest;
    let program = status
        .installations
        .iter()
        .find(|i| i.origin == Origin::Custom)
        .map(|i| i.program.clone())
        .unwrap_or_default();
    (
        m.id.clone(),
        irori_engines::custom::CustomEngine {
            name: m.name.clone(),
            program,
            args: irori_engines::custom::args_line(&m.launch.args),
            systems: m.systems.clone(),
        },
    )
}

pub(super) fn not_downloadable_text(m: &irori_engines::EngineManifest, host: Host) -> SharedString {
    let found_elsewhere = m.sources.iter().any(|s| !s.is_managed());
    let hosts = match irori_engines::EngineUnavailable::no_build(m, host).map(|e| e.reason) {
        Some(irori_engines::Unavailable::NoBuild { hosts }) => hosts,
        _ => Vec::new(),
    };
    if found_elsewhere || hosts.is_empty() {
        return t_args("manage.emulators.not_downloadable", &[("engine", &m.name)]);
    }
    let hosts: Vec<String> = hosts
        .iter()
        .map(|h| irori_engines::host::label(h))
        .collect();
    t_args(
        "manage.emulators.no_build",
        &[("engine", &m.name), ("hosts", &hosts.join(", "))],
    )
}

#[cfg(test)]
mod tests {
    use irori_engines::Os;

    use super::*;

    fn built_in_manifest(id: &str) -> EngineManifest {
        let json = irori_engines::BUILT_IN
            .iter()
            .find(|(built_in_id, _)| *built_in_id == id)
            .map(|(_, json)| *json)
            .expect("built-in engine");
        EngineManifest::parse(json).expect("built-in manifest")
    }

    #[test]
    fn every_catalog_system_has_a_bundled_logo() {
        for sys in systems::all() {
            assert!(
                SystemLogo::of(&sys.id, rems(8.), rems(4.)).is_some(),
                "missing bundled SVG logo for system {}",
                sys.id
            );
        }
    }

    #[test]
    fn maker_filter_groups_all_catalog_makers() {
        assert!(MakerFilter::Sony.matches("Sony", false));
        assert!(!MakerFilter::Sony.matches("Nintendo", true));
        assert!(MakerFilter::PcAndArcade.matches("NEC", false));
        assert!(MakerFilter::PcAndArcade.matches("Various", false));
        assert!(MakerFilter::PcAndArcade.matches("id Software", false));
        assert!(!MakerFilter::PcAndArcade.matches("Microsoft", false));
        assert!(MakerFilter::Ready.matches("Sony", true));
        assert!(!MakerFilter::Ready.matches("Sony", false));
    }

    #[test]
    fn can_install_engine_checks_host_and_flatpak() {
        let linux = Host {
            os: Os::Linux,
            arch: "x86_64",
        };
        let dolphin = built_in_manifest("dolphin");
        assert!(!can_install_engine(&dolphin, linux, false));
        assert!(can_install_engine(&dolphin, linux, true));
        let ryujinx = built_in_manifest("ryujinx");
        assert!(!can_install_engine(&ryujinx, linux, false));
        assert!(can_install_engine(&ryujinx, linux, true));
    }

    #[test]
    fn systems_attention_ignores_systems_without_games() {
        assert!(!system_needs_attention(0, false, true));
        assert!(!system_needs_attention(0, false, false));
        assert!(system_needs_attention(2, false, false));
        assert!(system_needs_attention(2, true, true));
        assert!(!system_needs_attention(2, true, false));
    }
}
