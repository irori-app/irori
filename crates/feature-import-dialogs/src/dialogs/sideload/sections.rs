//! Collapsible form sections, ROM detection, readiness hints, and path rows.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::form::{Field, field, v_form};
use gpui_kit::component::input::{Input, InputState, Textarea};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::SideloadPlatform;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, icon_halo};
use irori_ui::theme::UiColors;
use irori_ui::wine_choice::WineChoice;
use irori_ui::{Route, navigate};

use crate::dialogs::steamgrid::ArtKindExt as _;
use crate::dialogs::{CapsuleBtnExt as _, field_block, muted_xs, optional_text, outline_btn, text};

use super::SideloadDialog;
use super::helpers::{active_accent, apply_pending_links, game_overrides, hero_card, set_input};

pub(super) use super::rom_systems::{RomSystemSelect, detect_emulated_path, rom_system_items};

struct CardHeader {
    card_id: Option<&'static str>,
    toggle_id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: SharedString,
    pill: Option<AnyElement>,
    summary: SharedString,
    expanded: bool,
    collapsed_action: SharedString,
}

fn collapsible_card(
    h: CardHeader,
    on_toggle: impl Fn(&mut SideloadDialog, &mut Context<SideloadDialog>) + 'static,
    body: Option<AnyElement>,
    cx: &mut Context<SideloadDialog>,
) -> AnyElement {
    let (c, strong) = (UiColors::of(cx), hairline_strong(cx));
    let hover = c.secondary.opacity(0.55);
    let (chev, act) = if h.expanded {
        (IconName::ChevronUp, t("library.sideload.hide"))
    } else {
        (IconName::ChevronDown, h.collapsed_action)
    };
    let toggle = h_flex()
        .id(ElementId::Name(h.toggle_id.into()))
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |t, _, _, cx| on_toggle(t, cx)))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .child(icon_halo(h.icon, h.tone, rems(1.45), cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.fg)
                                        .truncate()
                                        .child(h.title),
                                )
                                .children(h.pill),
                        )
                        .child(muted_xs(h.summary, cx).truncate()),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(c.muted)
                .child(act)
                .child(Icon::new(chev).xsmall()),
        );
    let card = v_flex()
        .w_full()
        .rounded(rems(0.75))
        .bg(c.secondary.opacity(0.35))
        .border_1()
        .border_color(if h.expanded { strong } else { c.hairline })
        .overflow_hidden()
        .child(toggle)
        .children(body);
    match h.card_id {
        Some(id) => card
            .id(ElementId::Name(id.into()))
            .debug_selector(move || id.into())
            .into_any_element(),
        None => card.into_any_element(),
    }
}

fn form_field(label: SharedString, hint: Option<SharedString>, child: impl IntoElement) -> Field {
    let f = field().label(label).child(child);
    match hint {
        Some(h) => f.description(h),
        None => f,
    }
}

impl SideloadDialog {
    pub(super) fn can_be_not_installed(&self) -> bool {
        !self.s.emulated
            && !self.s.flatpak_mode
            && !self.s.ms_store_mode
            && self.platform != SideloadPlatform::Browser
            && self.launch_link.is_none()
            && self.s.replaces.is_none()
    }

    pub(super) fn is_not_installed_mode(&self) -> bool {
        self.s.not_installed && self.can_be_not_installed()
    }

    pub(super) fn render_not_installed_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .id("sideload-not-installed-row")
            .debug_selector(|| "sideload-not-installed-row".into())
            .w_full()
            .gap_1()
            .child(
                Switch::new("sideload-not-installed")
                    .label(t("library.sideload.not_installed"))
                    .checked(self.s.not_installed)
                    .on_change(cx.listener(|t, v: &bool, _, cx| {
                        t.s.not_installed = *v;
                        t.error = None;
                        cx.notify();
                    })),
            )
            .child(muted_xs(t("library.sideload.not_installed_help"), cx))
            .into_any_element()
    }

    pub(super) fn selected_rom_system(&self, cx: &App) -> Option<String> {
        self.rom_system_select.read(cx).selected_value().cloned()
    }

    pub(super) fn schedule_rom_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some()
            || self.s.replaces.is_some()
            || crate::emulation_store(cx).is_none()
        {
            return;
        }
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            self.s._detect_rom_task = None;
            return;
        }
        let path = PathBuf::from(&raw);
        let emulation = crate::emulation_store(cx);
        let task = cx
            .background_executor()
            .spawn(async move { detect_emulated_path(&path, emulation.as_ref()) });
        self.s._detect_rom_task = Some(cx.spawn_in(window, async move |this, cx| {
            let detected = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if text(&this.executable, cx) != raw {
                    return;
                }
                let mut changed = false;
                if let Some(sys) = detected {
                    let id = sys.id.clone();
                    this.rom_system_select
                        .update(cx, |s, cx| s.set_selected_value(&id, w, cx));
                    if !this.s.emulated {
                        (this.s.emulated, this.s.rom_auto_switched) =
                            (true, Some(sys.name.clone().into()));
                    }
                    changed = true;
                }
                if (detected.is_some() || this.s.emulated)
                    && text(&this.title, cx).is_empty()
                    && let Some(stem) = Path::new(&raw).file_stem().and_then(|s| s.to_str())
                {
                    let parsed_title = crate::emulation_store(cx)
                        .map(|e| e.parse_rom_title(stem))
                        .unwrap_or_else(|| stem.to_string());
                    if !parsed_title.is_empty() {
                        set_input(&this.title, parsed_title, w, cx);
                        this.schedule_auto_match(w, cx);
                        changed = true;
                    }
                }
                if changed {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn add_as_rom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::emulation_store(cx) else {
            return;
        };
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            return self.set_error(t("library.sideload.hint.enter_rom"), cx);
        }
        let (path, system, title) = (
            PathBuf::from(raw),
            self.selected_rom_system(cx),
            optional_text(&self.title, cx),
        );
        let (cover, square, wide, bg, logo, icon, dev) = (
            optional_text(&self.cover, cx),
            self.s.pending_square.clone(),
            self.s.pending_wide.clone(),
            optional_text(&self.background, cx),
            self.s.pending_logo.clone(),
            optional_text(&self.icon, cx),
            optional_text(&self.developer, cx),
        );
        let genres: Vec<String> = text(&self.genres, cx)
            .split(',')
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned)
            .collect();
        let mut pending_extra = self.collect_pending_extra(cx);
        let desc = self.description.read(cx).value().trim().to_owned();
        if !desc.is_empty() {
            pending_extra.description = Some(desc);
        }
        if let Some(rd) = optional_text(&self.release_date, cx) {
            pending_extra.release_date = Some(rd);
        }
        let (pending_links, b) = (self.s.pending_links.clone(), irori_ui::backend(cx));
        (self.s.saving, self.error) = (true, None);
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let id = store.add_game(&path, system.as_deref(), title).await?;
            if cover.is_some()
                || square.is_some()
                || wide.is_some()
                || bg.is_some()
                || logo.is_some()
                || icon.is_some()
                || dev.is_some()
                || !genres.is_empty()
            {
                let mut o = game_overrides(&b, &id).unwrap_or_default();
                (
                    o.art_cover,
                    o.art_square,
                    o.art_wide,
                    o.art_background,
                    o.art_logo,
                    o.art_icon,
                    o.developer,
                ) = (
                    cover.or(o.art_cover),
                    square.or(o.art_square),
                    wide.or(o.art_wide),
                    bg.or(o.art_background),
                    logo.or(o.art_logo),
                    icon.or(o.art_icon),
                    dev.or(o.developer),
                );
                if !genres.is_empty() {
                    o.genres = Some(genres);
                }
                b.userdata.set_overrides(&id, o);
            }
            apply_pending_links(&b, &id, &pending_links);
            if pending_extra != irori_services::FetchedApply::default() {
                b.apply_fetched_metadata(&id, pending_extra).await;
            }
            Ok(id)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.s.saving = false;
                match result {
                    Ok(id) => {
                        this.discard_provisional(cx);
                        w.close_dialog(cx);
                        navigate(Route::Game(id), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_hints(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if self.s.emulated
            && let Some(system) = &self.s.rom_auto_switched
        {
            out.push(
                hero_card(
                    "sideload-rom-hint",
                    IconName::Info,
                    PillTone::Info,
                    t("library.sideload.rom_hint.title"),
                    t_args(
                        "library.sideload.rom_hint.body",
                        &[("system", system.as_ref())],
                    ),
                )
                .into_any_element(),
            );
        } else if self.editing.is_none() {
            let (c, active_fg) = (UiColors::of(cx), active_accent(cx));
            let quick = |id: &'static str, lbl, icon, tip, open: fn(&mut Window, &mut App)| {
                outline_btn(id, lbl, move |_, w, cx| {
                    w.close_dialog(cx);
                    open(w, cx);
                })
                .with_size(Size::XSmall)
                .with_icon(icon)
                .with_tip(tip)
            };
            let shortcuts = h_flex()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .min_w_0()
                .child(
                    muted_xs(t("library.sideload.quick_import"), cx)
                        .font_medium()
                        .pr_1(),
                )
                .child(quick(
                    "sideload-folder",
                    t("library.sideload.scan_folder_chip"),
                    IconName::FolderPlus,
                    t("library.folder.open_tooltip"),
                    irori_ui::import_dialogs::open_add_folder_dialog,
                ))
                .when(cfg!(target_os = "linux"), |el| {
                    el.child(quick(
                        "sideload-lutris",
                        t("library.sideload.lutris_chip"),
                        IconName::ScrollText,
                        t("library.sideload.lutris_script_tooltip"),
                        |w, cx| crate::dialogs::lutris::open_lutris_installer(None, w, cx),
                    ))
                });
            let accounts = Button::new("sideload-accounts")
                .xsmall()
                .outline()
                .rounded_full()
                .text_color(active_fg)
                .label(t("library.sideload.accounts_link"))
                .child(Icon::new(IconName::ArrowRight).xsmall())
                .tooltip(t("library.sideload.store_hint.body"))
                .on_click(|_, w, cx| {
                    w.close_dialog(cx);
                    navigate(Route::Stores, cx);
                });
            out.push(
                h_flex()
                    .id("sideload-quick-bar")
                    .debug_selector(|| "sideload-quick-bar".into())
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .pb_2p5()
                    .border_b_1()
                    .border_color(c.hairline)
                    .child(shortcuts)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(muted_xs(t("library.sideload.store_game_prompt"), cx))
                            .child(accounts),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    pub(super) fn launch_details_count(&self, cx: &App) -> usize {
        let cnt = |inputs: &[&Entity<InputState>]| {
            inputs.iter().filter(|i| !text(i, cx).is_empty()).count()
        };
        let track_active = usize::from(
            self.track_mode != super::track::TrackMode::Auto && self.launch_link.is_none(),
        );
        let mode = if self.is_not_installed_mode() {
            0
        } else if self.platform == SideloadPlatform::Browser {
            cnt(&[&self.user_agent]) + usize::from(self.fullscreen)
        } else if self.s.flatpak_mode {
            cnt(&[&self.arguments, &self.env_vars, &self.working_dir]) + track_active
        } else if self.s.ms_store_mode {
            track_active
        } else {
            cnt(&[&self.arguments, &self.env_vars, &self.install_folder])
                + usize::from(self.is_native() && !text(&self.command, cx).is_empty())
                + track_active
        };
        mode + cnt(&[&self.developer, &self.release_date, &self.genres])
            + usize::from(!self.description.read(cx).value().trim().is_empty())
    }

    pub(super) fn readiness_hint(&self, cx: &App) -> (SharedString, bool) {
        if self.s.emulated {
            return if text(&self.executable, cx).is_empty() {
                (t("library.sideload.hint.enter_rom"), false)
            } else if self.selected_rom_system(cx).is_none() {
                (t("library.sideload.hint.choose_system"), false)
            } else {
                (t("library.sideload.hint.ready"), true)
            };
        }
        if self.s.flatpak_mode {
            if self.s.flatpak.selected.is_none() {
                return (t("library.sideload.hint.choose_flatpak"), false);
            }
            if text(&self.title, cx).is_empty() {
                return (t("library.sideload.hint.enter_title"), false);
            }
            if let Some(err) = self.track_readiness_error(cx) {
                return (err, false);
            }
            return (t("library.sideload.hint.ready"), true);
        }
        if self.s.ms_store_mode {
            if self.s.ms_store.selected.is_none() {
                return (t("library.sideload.hint.choose_ms_store"), false);
            }
            if text(&self.title, cx).is_empty() {
                return (t("library.sideload.hint.enter_title"), false);
            }
            if let Some(err) = self.track_readiness_error(cx) {
                return (err, false);
            }
            return (t("library.sideload.hint.ready"), true);
        }
        if text(&self.title, cx).is_empty() {
            return (t("library.sideload.hint.enter_title"), false);
        }
        if self.platform == SideloadPlatform::Browser {
            return if text(&self.url, cx).is_empty() {
                (t("library.sideload.hint.enter_url"), false)
            } else {
                (t("library.sideload.hint.ready"), true)
            };
        }
        if self.is_not_installed_mode() {
            return (t("library.sideload.hint.ready"), true);
        }
        let has_cmd = self.is_native() && !text(&self.command, cx).is_empty();
        if text(&self.executable, cx).is_empty()
            && !has_cmd
            && self.launch_link.is_none()
            && !self.editing_unlinked_synced
        {
            return (t("library.sideload.hint.enter_executable"), false);
        }
        if self.launch_link.is_none()
            && let Some(err) = self.track_readiness_error(cx)
        {
            return (err, false);
        }
        (t("library.sideload.hint.ready"), true)
    }

    pub(super) fn render_compatibility_card(
        &self,
        wine: Entity<WineChoice>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (build_name, customized, no_builds, custom_pfx, shared_pfx) = {
            let w = wine.read(cx);
            (
                w.build_summary(cx),
                w.is_customized(cx),
                w.has_no_builds(),
                w.has_custom_prefix(cx),
                w.uses_shared_default(cx),
            )
        };
        let expanded = self.compat_expanded || no_builds;
        let summary = if custom_pfx {
            t_args(
                "library.sideload.compat_summary_custom",
                &[("build", build_name.as_ref())],
            )
        } else if shared_pfx {
            t_args(
                "library.sideload.compat_summary_shared",
                &[("build", build_name.as_ref())],
            )
        } else {
            t_args(
                "library.sideload.compat_summary_per_game",
                &[("build", build_name.as_ref())],
            )
        };
        let c = UiColors::of(cx);
        let pill = if no_builds {
            Pill::tonal(t("library.sideload.compat_no_runtime"), PillTone::Warning)
        } else if self.created_prefix.is_some() {
            Pill::tonal(t("library.sideload.compat_prefix_ready"), PillTone::Success)
        } else if customized {
            Pill::tonal(t("library.sideload.compat_customized"), PillTone::Primary)
        } else {
            Pill::neutral(t("library.sideload.compat_default"))
        };
        let prefix_tools =
            (expanded && self.editing.is_none()).then(|| self.render_prefix_tools(no_builds, cx));
        let tool_toggle = (expanded && self.editing.is_none()).then(|| {
            Switch::new("sideload-prefix-tool")
                .label(t("library.sideload.prefix_tool_toggle"))
                .checked(self.s.is_prefix_tool)
                .on_change(cx.listener(|t, v: &bool, _, cx| {
                    t.s.is_prefix_tool = *v;
                    cx.notify();
                }))
        });
        let body = expanded.then(|| {
            v_flex()
                .id("sideload-compatibility-body")
                .debug_selector(|| "sideload-compatibility-body".into())
                .w_full()
                .p_3()
                .gap_3()
                .bg(c.bg.opacity(0.35))
                .border_t_1()
                .border_color(c.hairline)
                .child(wine)
                .children(tool_toggle)
                .children(prefix_tools)
                .into_any_element()
        });
        collapsible_card(
            CardHeader {
                card_id: Some("sideload-compatibility-card"),
                toggle_id: "sideload-compatibility-toggle",
                icon: IconName::Cpu,
                tone: c.info,
                title: t("library.sideload.compatibility"),
                pill: Some(pill.into_any_element()),
                summary,
                expanded,
                collapsed_action: t("library.sideload.customize"),
            },
            |t, cx| {
                t.compat_expanded = !t.compat_expanded;
                cx.notify();
            },
            body,
            cx,
        )
    }

    pub(super) fn render_launch_details_card(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.launch_details_count(cx);
        let c = UiColors::of(cx);
        let chart_5 = cx.theme().chart_5;
        let count_pill = (count > 0).then(|| {
            let lbl = if count == 1 {
                t("library.sideload.launch_details_count_one")
            } else {
                t_args(
                    "library.sideload.launch_details_count_other",
                    &[("count", &count.to_string())],
                )
            };
            Pill::tonal(lbl, PillTone::Primary).into_any_element()
        });
        let mut detail_preview: Vec<String> = Vec::new();
        if let Some(dev) = optional_text(&self.developer, cx) {
            detail_preview.push(dev);
        }
        if let Some(rd) = optional_text(&self.release_date, cx) {
            let year = rd
                .get(..4)
                .filter(|y| y.chars().all(|c| c.is_ascii_digit()));
            detail_preview.push(year.unwrap_or(&rd).to_owned());
        }
        if let Some(genres) = optional_text(&self.genres, cx) {
            detail_preview.push(genres);
        }
        if !self.description.read(cx).value().trim().is_empty() {
            detail_preview.push(t("library.meta_fetch.field_description").to_string());
        }
        let summary: SharedString = if !detail_preview.is_empty() {
            detail_preview.join(" · ").into()
        } else if count > 0 {
            t("library.sideload.launch_details_configured")
        } else {
            t("library.sideload.launch_details_summary")
        };
        let body = self.more.then(|| {
            let mut form = v_form();
            if self.is_not_installed_mode() {
                // Metadata-only details for an uninstalled manual game.
            } else if self.platform == SideloadPlatform::Browser {
                let fs = Switch::new("sideload-fullscreen")
                    .label(t("library.sideload.fullscreen"))
                    .checked(self.fullscreen)
                    .on_change(cx.listener(|t, v: &bool, _, cx| {
                        t.fullscreen = *v;
                        cx.notify();
                    }));
                form = form
                    .child(form_field(
                        t("library.sideload.field.user_agent"),
                        Some(t("library.sideload.user_agent_hint")),
                        Input::new(&self.user_agent),
                    ))
                    .child(field().label_indent(false).child(fs));
            } else if self.s.ms_store_mode {
                form = form.child(form_field(
                    t("library.sideload.field.track"),
                    None,
                    self.render_track_control(window, cx),
                ));
            } else {
                let env_ctrl = div()
                    .id("sideload-env-vars")
                    .debug_selector(|| "sideload-env-vars".into())
                    .w_full()
                    .child(Input::new(&self.env_vars));
                form = form
                    .child(form_field(
                        t("library.sideload.field.arguments"),
                        None,
                        Input::new(&self.arguments),
                    ))
                    .child(form_field(
                        t("library.sideload.field.env_vars"),
                        Some(t("library.sideload.env_vars_hint")),
                        env_ctrl,
                    ));
                if self.s.flatpak_mode {
                    form = form.child(form_field(
                        t("library.sideload.field.working_dir"),
                        Some(t("library.sideload.working_dir_hint")),
                        self.path_row("browse-working-dir", |t| &t.working_dir, true, window, cx),
                    ));
                } else {
                    if self.is_native() {
                        form = form.child(form_field(
                            t("library.sideload.field.command"),
                            Some(t("library.sideload.command_hint")),
                            Input::new(&self.command),
                        ));
                    }
                    form = form.child(form_field(
                        t("library.sideload.field.install_folder"),
                        Some(t("library.sideload.install_folder_hint")),
                        self.path_row("browse-folder", |t| &t.install_folder, true, window, cx),
                    ));
                }
                if self.launch_link.is_none() {
                    form = form.child(form_field(
                        t("library.sideload.field.track"),
                        None,
                        self.render_track_control(window, cx),
                    ));
                }
            }
            let half = |lbl, inp: &Entity<InputState>| {
                field_block(lbl, None, Input::new(inp).into_any_element(), cx)
                    .flex_1()
                    .min_w_0()
            };
            let dev_pair = h_flex()
                .w_full()
                .gap_3()
                .child(half(t("library.sideload.field.developer"), &self.developer))
                .child(half(
                    t("library.sideload.field.release_date"),
                    &self.release_date,
                ));
            form = form
                .child(field().label_indent(false).child(dev_pair))
                .child(form_field(
                    t("library.sideload.field.genres"),
                    Some(t("library.sideload.genres_hint")),
                    Input::new(&self.genres),
                ))
                .child(form_field(
                    t("library.sideload.field.description"),
                    Some(t("library.sideload.description_hint")),
                    Textarea::new(&self.description),
                ));
            div()
                .debug_selector(|| "sideload-panel-details".into())
                .w_full()
                .p_3()
                .bg(c.bg.opacity(0.35))
                .border_t_1()
                .border_color(c.hairline)
                .child(form)
                .into_any_element()
        });
        let launch_card = collapsible_card(
            CardHeader {
                card_id: None,
                toggle_id: "sideload-more",
                icon: IconName::SlidersHorizontal,
                tone: chart_5,
                title: t("library.sideload.launch_details"),
                pill: count_pill,
                summary,
                expanded: self.more,
                collapsed_action: t("library.sideload.configure"),
            },
            |t, cx| {
                t.more = !t.more;
                cx.notify();
            },
            body,
            cx,
        );
        self.with_sandbox_card(launch_card, cx)
    }

    pub(super) fn wine_setup(&self, cx: &App) -> Option<super::WineSetup> {
        (self.platform == SideloadPlatform::Windows)
            .then(|| {
                self.wine.as_ref().map(|w| {
                    let mut setup = w.read(cx).setup(cx);
                    if setup.prefix.is_empty()
                        && let Some(created) = &self.created_prefix
                    {
                        setup.prefix = super::path_str(&created.prefix);
                    }
                    setup
                })
            })
            .flatten()
    }

    pub(super) fn dialog_title(&self, cx: &App) -> SharedString {
        if let Some(p) = &self.picker {
            return p.read(cx).kind().title();
        }
        if self.s.fetcher.is_some() {
            return t("library.meta_fetch.title");
        }
        if self.editing.is_some() {
            t("library.sideload.title.edit")
        } else {
            t("library.sideload.title.add")
        }
    }
}
