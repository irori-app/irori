//! Collapsible form sections, ROM detection, readiness hints, and path rows.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::select::{SearchableVec, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_sideload::SideloadPlatform;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::wine_choice::WineChoice;
use irori_ui::{Route, navigate};

use super::{optional_text, text};

use super::SideloadDialog;
use super::helpers::*;

/// One emulated console or computer in the searchable system dropdown.
#[derive(Debug, Clone)]
pub(super) struct RomSystemItem {
    pub(super) id: String,
    pub(super) title: SharedString,
}

impl SelectItem for RomSystemItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &String {
        &self.id
    }
}

pub(super) type RomSystemSelect = SelectState<SearchableVec<RomSystemItem>>;

pub(super) fn rom_system_items() -> SearchableVec<RomSystemItem> {
    let mut items: Vec<RomSystemItem> = irori_engines::systems::all()
        .iter()
        .map(|s| RomSystemItem {
            id: s.id.clone(),
            title: SharedString::from(if s.short.eq_ignore_ascii_case(&s.name) {
                s.name.clone()
            } else {
                format!("{} ({})", s.name, s.short)
            }),
        })
        .collect();
    items.sort_by_key(|i| i.title.to_lowercase());
    SearchableVec::new(items)
}

/// Detect which emulated system a picked file or folder belongs to across every
/// system in the Emulators catalog (single/compound extensions, ISO9660 disc
/// markers, binary headers, and game folders such as PS3/PS4/PS5/DOS).
/// Blocking; call off the UI thread.
pub(super) fn detect_emulated_path(path: &Path) -> Option<&'static irori_engines::System> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() {
        for sys in irori_engines::systems::all() {
            if !sys.folder_main.is_empty()
                && sys.folder_main.iter().any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
            if !sys.folder_title.is_empty()
                && sys.folder_title.iter().any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
        }
        if irori_emulation::dos_program(path).is_some() {
            return irori_engines::systems::get("dos");
        }
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "exe"
            | "com"
            | "bat"
            | "cmd"
            | "ps1"
            | "vbs"
            | "sh"
            | "appimage"
            | "msi"
            | "lnk"
            | "desktop"
            | "app"
    ) {
        return None;
    }
    irori_engines::systems::detect(path, None)
}

impl SideloadDialog {
    pub(super) fn selected_rom_system(&self, cx: &App) -> Option<String> {
        self.rom_system_select.read(cx).selected_value().cloned()
    }

    /// Detect the console/system of `self.executable` off the UI thread and
    /// switch to Emulator mode automatically when a ROM is recognized.
    pub(super) fn schedule_rom_detection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() || self.replaces.is_some() || crate::emulation_store(cx).is_none()
        {
            return;
        }
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            self._detect_rom_task = None;
            return;
        }
        let path = PathBuf::from(&raw);
        let task = cx
            .background_executor()
            .spawn(async move { detect_emulated_path(&path) });
        self._detect_rom_task = Some(cx.spawn_in(window, async move |this, cx| {
            let detected = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Ignore stale results if the user already changed the path.
                if text(&this.executable, cx) != raw {
                    return;
                }
                if let Some(system) = detected {
                    let sys_id = system.id.clone();
                    this.rom_system_select
                        .update(cx, |s, cx| s.set_selected_value(&sys_id, window, cx));
                    if !this.emulated {
                        this.emulated = true;
                        this.rom_auto_switched = Some(system.name.clone().into());
                    }
                    // Replace a blank title with the cleaned ROM name.
                    if text(&this.title, cx).is_empty()
                        && let Some(stem) = Path::new(&raw).file_stem().and_then(|s| s.to_str())
                    {
                        let parsed = irori_emulation::parse_name(stem);
                        if !parsed.title.is_empty() {
                            this.title
                                .update(cx, |s, cx| s.set_value(parsed.title, window, cx));
                        }
                    }
                    cx.notify();
                }
            });
        }));
    }

    /// Put the picked ROM in the ROM library and open its page.
    pub(super) fn add_as_rom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::emulation_store(cx) else {
            return;
        };
        let raw = text(&self.executable, cx);
        if raw.is_empty() {
            self.error = Some(t("library.sideload.hint.enter_rom"));
            cx.notify();
            return;
        }
        let path = PathBuf::from(raw);
        let system = self.selected_rom_system(cx);
        let title = optional_text(&self.title, cx);
        let cover = optional_text(&self.cover, cx);
        let background = optional_text(&self.background, cx);
        let b = irori_ui::backend(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let id = store.add_game(&path, system.as_deref(), title).await?;
            if cover.is_some() || background.is_some() {
                let mut o = b
                    .userdata
                    .snapshot()
                    .overrides
                    .get(&id.key())
                    .cloned()
                    .unwrap_or_default();
                if let Some(c) = cover {
                    o.art_cover = Some(c);
                }
                if let Some(bg) = background {
                    o.art_background = Some(bg);
                }
                b.userdata.set_overrides(&id, o);
            }
            Ok(id)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(id) => {
                        this.discard_provisional(cx);
                        window.close_dialog(cx);
                        navigate(Route::Game(id), cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl SideloadDialog {
    /// The hints above the form: auto-switched console notice, or quick import bar.
    pub(super) fn render_hints(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let mut out = Vec::new();
        if self.emulated
            && let Some(system) = &self.rom_auto_switched
        {
            out.push(
                Alert::info(
                    "sideload-rom-hint",
                    t_args(
                        "library.sideload.rom_hint.body",
                        &[("system", system.as_ref())],
                    ),
                )
                .title(t("library.sideload.rom_hint.title"))
                .into_any_element(),
            );
        } else if self.editing.is_none() {
            let hairline = irori_ui::surface::hairline_color(cx);
            let active_fg = active_accent(cx);
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            let bar_bg = theme.secondary.opacity(0.4);
            let shortcuts = h_flex()
                .items_center()
                .flex_wrap()
                .gap_1p5()
                .min_w_0()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .pr_1()
                        .child(t("library.sideload.quick_import")),
                )
                .child(
                    Button::new("sideload-folder")
                        .xsmall()
                        .outline()
                        .rounded_full()
                        .icon(IconName::FolderPlus)
                        .label(t("library.sideload.scan_folder_chip"))
                        .tooltip(t("library.folder.open_tooltip"))
                        .on_click(|_, window, cx| {
                            window.close_dialog(cx);
                            crate::dialogs::folder::open_add_folder_dialog(window, cx);
                        }),
                )
                .when(cfg!(target_os = "linux"), |el| {
                    el.child(
                        Button::new("sideload-lutris")
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ScrollText)
                            .label(t("library.sideload.lutris_chip"))
                            .tooltip(t("library.sideload.lutris_script_tooltip"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                crate::dialogs::lutris::open_lutris_installer(None, window, cx);
                            }),
                    )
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
                    .px_3()
                    .py_2()
                    .rounded(rems(0.75))
                    .bg(bar_bg)
                    .border_1()
                    .border_color(hairline)
                    .child(shortcuts)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("library.sideload.store_game_prompt")),
                            )
                            .child(
                                Button::new("sideload-accounts")
                                    .xsmall()
                                    .ghost()
                                    .rounded_full()
                                    .text_color(active_fg)
                                    .label(t("library.sideload.accounts_link"))
                                    .child(Icon::new(IconName::ArrowRight).xsmall())
                                    .tooltip(t("library.sideload.store_hint.body"))
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                        navigate(Route::Stores, cx);
                                    }),
                            ),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// Count of optional fields currently filled inside "Launch & details".
    pub(super) fn launch_details_count(&self, cx: &App) -> usize {
        let browser = self.platform == SideloadPlatform::Browser;
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let mut count = 0usize;
        if browser {
            if !text(&self.user_agent, cx).is_empty() {
                count += 1;
            }
            if self.fullscreen {
                count += 1;
            }
        } else {
            if !text(&self.arguments, cx).is_empty() {
                count += 1;
            }
            if !text(&self.env_vars, cx).is_empty() {
                count += 1;
            }
            if native && !text(&self.command, cx).is_empty() {
                count += 1;
            }
            if !text(&self.install_folder, cx).is_empty() {
                count += 1;
            }
        }
        if !text(&self.developer, cx).is_empty() {
            count += 1;
        }
        if !text(&self.release_date, cx).is_empty() {
            count += 1;
        }
        if !text(&self.genres, cx).is_empty() {
            count += 1;
        }
        if !self.modes.is_empty() {
            count += 1;
        }
        if !self.description.read(cx).value().trim().is_empty() {
            count += 1;
        }
        count
    }

    /// Plain-language readiness hint for the footer bar.
    pub(super) fn readiness_hint(&self, cx: &App) -> (SharedString, bool) {
        if self.emulated {
            if text(&self.executable, cx).is_empty() {
                return (t("library.sideload.hint.enter_rom"), false);
            }
            if self.selected_rom_system(cx).is_none() {
                return (t("library.sideload.hint.choose_system"), false);
            }
            return (t("library.sideload.hint.ready"), true);
        }
        if text(&self.title, cx).is_empty() {
            return (t("library.sideload.hint.enter_title"), false);
        }
        if self.platform == SideloadPlatform::Browser {
            if text(&self.url, cx).is_empty() {
                return (t("library.sideload.hint.enter_url"), false);
            }
            return (t("library.sideload.hint.ready"), true);
        }
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let has_command = native
            && !text(&self.command, cx).is_empty()
            && !text(&self.install_folder, cx).is_empty();
        let has_exec = !text(&self.executable, cx).is_empty();
        if !has_exec && !has_command && self.launch_link.is_none() {
            return (t("library.sideload.hint.enter_executable"), false);
        }
        (t("library.sideload.hint.ready"), true)
    }

    /// Collapsible Compatibility card holding Wine/Proton build and Prefix.
    pub(super) fn render_compatibility_card(
        &self,
        wine: Entity<WineChoice>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (build_name, customized, no_builds, has_custom_prefix) = {
            let w = wine.read(cx);
            (
                w.build_summary(cx),
                w.is_customized(cx),
                w.has_no_builds(),
                !w.setup(cx).prefix.is_empty(),
            )
        };
        let expanded = self.compat_expanded || no_builds;
        let summary = if has_custom_prefix {
            t_args(
                "library.sideload.compat_summary_custom",
                &[("build", build_name.as_ref())],
            )
        } else {
            t_args(
                "library.sideload.compat_summary_auto",
                &[("build", build_name.as_ref())],
            )
        };

        let hairline = irori_ui::surface::hairline_color(cx);
        let hairline_strong = irori_ui::surface::hairline_strong(cx);
        let theme = cx.theme();
        let card_bg = theme.secondary.opacity(0.35);
        let body_bg = theme.background.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let warning = theme.warning;
        let icon_bg = theme.muted.opacity(0.65);
        let pill_muted_bg = theme.muted.opacity(0.75);
        let active_fg = active_accent(cx);
        let warn_fg = legible(warning, &[theme.background], TEXT_CONTRAST, cx);

        let (pill_label, pill_bg, pill_fg) = if no_builds {
            (
                t("library.sideload.compat_no_runtime"),
                warning.opacity(0.18),
                warn_fg,
            )
        } else if customized {
            (
                t("library.sideload.compat_customized"),
                primary.opacity(0.16),
                active_fg,
            )
        } else {
            (t("library.sideload.compat_default"), pill_muted_bg, muted)
        };

        v_flex()
            .id("sideload-compatibility-card")
            .debug_selector(|| "sideload-compatibility-card".into())
            .w_full()
            .rounded(rems(0.75))
            .bg(card_bg)
            .border_1()
            .border_color(if expanded { hairline_strong } else { hairline })
            .overflow_hidden()
            .child(
                h_flex()
                    .id("sideload-compatibility-toggle")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.compat_expanded = !this.compat_expanded;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .p_1p5()
                                    .rounded(rems(0.45))
                                    .bg(icon_bg)
                                    .border_1()
                                    .border_color(hairline)
                                    .text_color(muted)
                                    .child(Icon::new(IconName::Cpu).xsmall()),
                            )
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
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(t("library.sideload.compatibility")),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(pill_bg)
                                                    .text_xs()
                                                    .font_medium()
                                                    .text_color(pill_fg)
                                                    .child(pill_label),
                                            ),
                                    )
                                    .child(
                                        div().text_xs().text_color(muted).truncate().child(summary),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(if expanded {
                                t("library.sideload.hide")
                            } else {
                                t("library.sideload.customize")
                            })
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            ),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .id("sideload-compatibility-body")
                        .debug_selector(|| "sideload-compatibility-body".into())
                        .w_full()
                        .p_3()
                        .bg(body_bg)
                        .border_t_1()
                        .border_color(hairline)
                        .child(wine),
                )
            })
            .into_any_element()
    }

    /// Collapsible "Launch & details" card holding launch arguments,
    /// full-width environment variables, command/install folder, and metadata.
    pub(super) fn render_launch_details_card(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let browser = self.platform == SideloadPlatform::Browser;
        let native = matches!(
            self.platform,
            SideloadPlatform::Linux | SideloadPlatform::Mac
        );
        let count = self.launch_details_count(cx);
        let expanded = self.more;

        let hairline = irori_ui::surface::hairline_color(cx);
        let hairline_strong = irori_ui::surface::hairline_strong(cx);
        let theme = cx.theme();
        let card_bg = theme.secondary.opacity(0.35);
        let body_bg = theme.background.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.55);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let icon_bg = theme.muted.opacity(0.65);
        let active_fg = active_accent(cx);

        let count_pill = (count > 0).then(|| {
            let label = if count == 1 {
                t("library.sideload.launch_details_count_one")
            } else {
                t_args(
                    "library.sideload.launch_details_count_other",
                    &[("count", &count.to_string())],
                )
            };
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded_full()
                .bg(primary.opacity(0.16))
                .text_xs()
                .font_medium()
                .text_color(active_fg)
                .child(label)
        });

        let summary = if count > 0 {
            t("library.sideload.launch_details_configured")
        } else {
            t("library.sideload.launch_details_summary")
        };

        v_flex()
            .w_full()
            .rounded(rems(0.75))
            .bg(card_bg)
            .border_1()
            .border_color(if expanded { hairline_strong } else { hairline })
            .overflow_hidden()
            .child(
                h_flex()
                    .id("sideload-more")
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more = !this.more;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .p_1p5()
                                    .rounded(rems(0.45))
                                    .bg(icon_bg)
                                    .border_1()
                                    .border_color(hairline)
                                    .text_color(muted)
                                    .child(Icon::new(IconName::SlidersHorizontal).xsmall()),
                            )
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
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(t("library.sideload.launch_details")),
                                            )
                                            .children(count_pill),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(summary),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(if expanded {
                                t("library.sideload.hide")
                            } else {
                                t("library.sideload.configure")
                            })
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall(),
                            ),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .debug_selector(|| "sideload-panel-details".into())
                        .w_full()
                        .p_3()
                        .bg(body_bg)
                        .border_t_1()
                        .border_color(hairline)
                        .child(
                            v_form()
                                .when(!browser, |form| {
                                    form.child(
                                        field()
                                            .label(t("library.sideload.field.arguments"))
                                            .child(Input::new(&self.arguments)),
                                    )
                                    .child(
                                        field()
                                            .label(t("library.sideload.field.env_vars"))
                                            .description(t("library.sideload.env_vars_hint"))
                                            .child(
                                                div()
                                                    .id("sideload-env-vars")
                                                    .debug_selector(|| "sideload-env-vars".into())
                                                    .w_full()
                                                    .child(Input::new(&self.env_vars)),
                                            ),
                                    )
                                    .when(native, |form| {
                                        form.child(
                                            field()
                                                .label(t("library.sideload.field.command"))
                                                .description(t("library.sideload.command_hint"))
                                                .child(Input::new(&self.command)),
                                        )
                                    })
                                    .child(
                                        field()
                                            .label(t("library.sideload.field.install_folder"))
                                            .description(t("library.sideload.install_folder_hint"))
                                            .child(self.path_row(
                                                "browse-folder",
                                                |this| &this.install_folder,
                                                true,
                                                cx,
                                            )),
                                    )
                                })
                                .when(browser, |form| {
                                    form.child(
                                        field()
                                            .label(t("library.sideload.field.user_agent"))
                                            .description(t("library.sideload.user_agent_hint"))
                                            .child(Input::new(&self.user_agent)),
                                    )
                                    .child(
                                        field().label_indent(false).child(
                                            Switch::new("sideload-fullscreen")
                                                .label(t("library.sideload.fullscreen"))
                                                .checked(self.fullscreen)
                                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                                    this.fullscreen = *v;
                                                    cx.notify();
                                                })),
                                        ),
                                    )
                                })
                                .child(
                                    field().label_indent(false).child(
                                        h_flex()
                                            .w_full()
                                            .gap_3()
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    v_form().child(
                                                        field()
                                                            .label(t(
                                                                "library.sideload.field.developer",
                                                            ))
                                                            .child(Input::new(&self.developer)),
                                                    ),
                                                ),
                                            )
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    v_form().child(
                                                        field()
                                                            .label(t(
                                                                "library.sideload.field.release_date",
                                                            ))
                                                            .child(Input::new(&self.release_date)),
                                                    ),
                                                ),
                                            ),
                                    ),
                                )
                                .child(
                                    field()
                                        .label(t("library.sideload.field.genres"))
                                        .description(t("library.sideload.genres_hint"))
                                        .child(Input::new(&self.genres)),
                                )
                                .child(field().label(irori_ui::game_mode::title()).child(
                                    crate::dialogs::mode_boxes(
                                        &self.modes,
                                        |this: &mut Self| &mut this.modes,
                                        cx,
                                    ),
                                ))
                                .child(
                                    field()
                                        .label(t("library.sideload.field.description"))
                                        .description(t("library.sideload.description_hint"))
                                        .child(Textarea::new(&self.description)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}
