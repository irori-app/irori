use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::link::Link;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core::util::format_bytes;
use irori_scripts::{NativeLauncher, ScriptError, consent};
use irori_services::scripts::{autosetup_store_name, script_context};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate};

use super::super::text;
use super::state::{Choice, Refusal, Step, files_ready, native_game, refusal};
use super::{LutrisDialog, MAX_RESULTS};

pub(super) fn section(title: SharedString, cx: &App) -> Div {
    v_flex().gap_2().child(
        div()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(title),
    )
}

pub(super) fn muted(text: SharedString, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .min_w_0()
        .child(text)
}

pub(super) fn mono_block(id: &'static str, lines: Vec<String>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .id(id)
        .w_full()
        .max_h(rems(12.))
        .overflow_y_scroll()
        .p_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .children(lines.into_iter().map(|l| div().min_w_0().child(l)))
        .into_any_element()
}

fn native_launcher_name(launcher: NativeLauncher) -> &'static str {
    match launcher {
        NativeLauncher::EpicGames => "Epic Games Launcher",
        NativeLauncher::EaApp => "EA app",
        NativeLauncher::UbisoftConnect => "Ubisoft Connect",
    }
}

/// Why a script can't be picked, for its row.
fn choice_problem(choice: &Choice) -> Option<SharedString> {
    match &choice.script {
        Err(ScriptError::PreferNative { launcher }) => Some(t_args(
            "library.lutris.version.prefer_native",
            &[("launcher", native_launcher_name(*launcher))],
        )),
        Err(e) => Some(t_args(
            "library.lutris.version.refused",
            &[("error", &e.to_string())],
        )),
        Ok(script) => match refusal(script)? {
            Refusal::NeedsGame(game) => Some(t_args(
                "library.lutris.version.needs_game",
                &[("game", &game)],
            )),
            Refusal::Runner(runner) => Some(t_args(
                "library.lutris.version.runner",
                &[("runner", &runner)],
            )),
        },
    }
}

impl LutrisDialog {
    fn render_find(&self, cx: &mut Context<Self>) -> AnyElement {
        let results = self.results.as_deref().unwrap_or(&[]);
        let shown = results.len().min(MAX_RESULTS);
        let rows: Vec<AnyElement> = results
            .iter()
            .take(MAX_RESULTS)
            .enumerate()
            .map(|(ix, game)| {
                let detail = {
                    let mut parts: Vec<String> = Vec::new();
                    if let Some(year) = game.year {
                        parts.push(year.to_string());
                    }
                    if !game.platforms.is_empty() {
                        parts.push(game.platforms.join(", "));
                    }
                    parts.push(if game.installers == 1 {
                        t("library.lutris.find.scripts_one").to_string()
                    } else {
                        t_args(
                            "library.lutris.find.scripts_other",
                            &[("count", &game.installers.to_string())],
                        )
                        .to_string()
                    });
                    parts.join(" · ")
                };
                let (slug, name) = (game.slug.clone(), game.name.clone());
                Button::new(ElementId::Name(format!("lutris-result-{ix}").into()))
                    .ghost()
                    .w_full()
                    .h_auto()
                    .py_1()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .child(div().text_sm().truncate().w_full().child(game.name.clone()))
                            .child(muted(detail.into(), cx).truncate().w_full()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_game(slug.clone(), name.clone(), window, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let searched = self.results.is_some();
        v_flex()
            .gap_3()
            .child(div().text_sm().child(t("library.lutris.find.intro")))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.query)))
                    .child(
                        Button::new("lutris-search")
                            .primary()
                            .icon(IconName::Search)
                            .label(t("library.lutris.find.search"))
                            .loading(self.searching)
                            .disabled(self.searching)
                            .on_click(cx.listener(|this, _, window, cx| this.search(window, cx))),
                    ),
            )
            .when(searched && rows.is_empty() && !self.searching, |this| {
                this.child(muted(t("library.lutris.find.no_results"), cx))
            })
            .when(!rows.is_empty(), |this| {
                this.child(
                    v_flex()
                        .id("lutris-results")
                        .max_h(rems(18.))
                        .overflow_y_scroll()
                        .children(rows),
                )
            })
            .when(shown == MAX_RESULTS, |this| {
                this.child(muted(t("library.lutris.find.narrow"), cx))
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("lutris-open-file")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("library.lutris.find.open_file"))
                            .loading(self.loading)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_file(window, cx)),
                            ),
                    )
                    .child(muted(t("library.lutris.find.file_hint"), cx).flex_1()),
            )
            .into_any_element()
    }

    fn render_native_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let script = self.script()?;
        let autosetup = consent(
            &script,
            &script_context(&backend(cx).settings.app(), &script, &PathBuf::from("/")),
        )
        .autosetups
        .first()
        .map(|a| a.store);
        let native = {
            let library = models(cx).library.read(cx);
            native_game(&script.info.name, library.snapshot.games.iter())
        };
        if autosetup.is_none() && native.is_none() {
            return None;
        }
        let store = match (&native, autosetup) {
            (Some(id), _) => id.runner.store_name().to_string(),
            (None, Some(store)) => autosetup_store_name(store).to_string(),
            (None, None) => return None,
        };
        Some(
            v_flex()
                .gap_2()
                .child(
                    Alert::info(
                        "lutris-native",
                        t_args(
                            "library.lutris.native.body",
                            &[("title", &script.info.name), ("store", &store)],
                        ),
                    )
                    .title(t("library.lutris.native.title")),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("lutris-native-open")
                            .small()
                            .icon(IconName::ExternalLink)
                            .label(if native.is_some() {
                                t("library.lutris.native.open_game")
                            } else {
                                t("library.lutris.native.open_accounts")
                            })
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                match &native {
                                    Some(id) => navigate(Route::Game(id.clone()), cx),
                                    None => navigate(Route::Stores, cx),
                                }
                            }),
                    ),
                )
                .into_any_element(),
        )
    }

    fn render_version(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = self.game.as_ref().map(|g| g.1.clone()).unwrap_or_default();
        let page = self.page_url.clone();
        let rows: Vec<AnyElement> = self
            .choices
            .iter()
            .enumerate()
            .map(|(ix, choice)| {
                let problem = choice_problem(choice);
                let selected = self.selected == Some(ix);
                let theme = cx.theme();
                let mut facts = vec![
                    t_args(
                        "library.lutris.version.runner_name",
                        &[("runner", &choice.runner)],
                    )
                    .to_string(),
                ];
                if let Some(author) = &choice.author {
                    facts.push(
                        t_args("library.lutris.version.by", &[("author", author)]).to_string(),
                    );
                }
                if let Some(date) = &choice.date {
                    facts.push(date.clone());
                }
                let enabled = problem.is_none();
                v_flex()
                    .id(ElementId::Name(format!("lutris-choice-{ix}").into()))
                    .gap_1()
                    .p_3()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if selected { theme.ring } else { theme.border })
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected = Some(ix);
                                cx.notify();
                            }))
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Checkbox::new(ElementId::Name(format!("lutris-pick-{ix}").into()))
                                    .checked(selected)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if enabled {
                                            this.selected = Some(ix);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(choice.version.clone()),
                            )
                            .child(Tag::secondary().xsmall().child(choice.runner.clone())),
                    )
                    .child(muted(facts.join(" · ").into(), cx).truncate())
                    .when_some(choice.description.clone(), |d, text| {
                        d.child(div().text_xs().min_w_0().child(text))
                    })
                    .when_some(choice.notes.clone(), |d, text| {
                        d.child(muted(text.into(), cx))
                    })
                    .when_some(problem, |d, problem| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .min_w_0()
                                .child(problem),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_base()
                            .font_semibold()
                            .truncate()
                            .child(name),
                    )
                    .when_some(page, |d, page| {
                        d.child(
                            Link::new("lutris-page")
                                .href(page)
                                .child(t("library.lutris.version.page")),
                        )
                    }),
            )
            .child(muted(t("library.lutris.version.attribution"), cx))
            .children(self.render_native_banner(cx))
            .when(self.loading, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .child(Spinner::new().small())
                        .child(muted(t("library.lutris.version.loading"), cx)),
                )
            })
            .when(
                !self.loading && rows.is_empty() && self.error.is_none(),
                |d| d.child(muted(t("library.lutris.version.none"), cx)),
            )
            .child(
                v_flex()
                    .id("lutris-choices")
                    .gap_2()
                    .max_h(rems(22.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_destination(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .child(div().text_sm().child(t("library.lutris.destination.intro")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.destination)),
                    )
                    .child(
                        Button::new("lutris-destination-browse")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("library.common.browse"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.browse_destination(window, cx)
                            })),
                    ),
            )
            .when_some(self.free_space, |d, free| {
                d.child(muted(
                    t_args(
                        "library.lutris.destination.free",
                        &[("size", &format_bytes(free))],
                    ),
                    cx,
                ))
            })
            .into_any_element()
    }

    fn render_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(plan) = &self.consent else {
            return div().into_any_element();
        };
        let user_rows: Vec<AnyElement> = plan
            .user_files
            .iter()
            .enumerate()
            .map(|(ix, f)| {
                let chosen = self.picked.get(&f.file_id);
                let id = f.file_id.clone();
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .min_w_0()
                                    .child(f.prompt.clone().unwrap_or_else(|| f.file_id.clone())),
                            )
                            .child(
                                muted(
                                    chosen
                                        .map(|p| SharedString::from(p.display().to_string()))
                                        .unwrap_or_else(|| t("library.lutris.files.not_chosen")),
                                    cx,
                                )
                                .truncate(),
                            ),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("lutris-file-{ix}").into()))
                            .outline()
                            .small()
                            .icon(IconName::FolderOpen)
                            .label(t("library.lutris.files.choose"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_user_file(id.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let downloads: Vec<AnyElement> = plan
            .downloads
            .iter()
            .map(|d| {
                let size = match d.size {
                    Some(size) => SharedString::from(format_bytes(size)),
                    None if self.probing => t("library.lutris.files.size_checking"),
                    None => t("library.lutris.files.size_unknown"),
                };
                h_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Download)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(d.file_id.clone()))
                            .child(muted(d.host.clone().into(), cx).truncate()),
                    )
                    .child(muted(size, cx))
                    .into_any_element()
            })
            .collect();
        let steam: Vec<AnyElement> = plan
            .steam_files
            .iter()
            .map(|s| {
                muted(
                    t_args(
                        "library.lutris.files.steam",
                        &[("appid", &s.appid), ("path", &s.path)],
                    ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        v_flex()
            .gap_4()
            .when(!user_rows.is_empty(), |d| {
                d.child(
                    section(t("library.lutris.files.yours"), cx)
                        .child(muted(t("library.lutris.files.yours_hint"), cx))
                        .children(user_rows),
                )
            })
            .when(!downloads.is_empty(), |d| {
                d.child(section(t("library.lutris.files.downloads"), cx).children(downloads))
            })
            .when(!steam.is_empty(), |d| {
                d.child(section(t("library.lutris.files.steam_title"), cx).children(steam))
            })
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let step = self.step;
        let back = step.back(self.has_files()).filter(|_| step != Step::Failed);
        let next_label = match step {
            Step::Consent => t("library.lutris.consent.install"),
            _ => t("library.lutris.next"),
        };
        let can_next = match step {
            Step::Version => self.script().is_some_and(|s| refusal(&s).is_none()),
            Step::Destination => !text(&self.destination, cx).is_empty(),
            Step::Files => self
                .consent
                .as_ref()
                .is_some_and(|c| files_ready(c, &self.picked)),
            Step::Consent => self.consent.as_ref().is_some_and(|c| self.checks.ready(c)),
            _ => false,
        };
        h_flex()
            .gap_2()
            .justify_between()
            .child(h_flex().gap_2().when_some(back, |d, _| {
                d.child(
                    Button::new("lutris-back")
                        .ghost()
                        .icon(IconName::ArrowLeft)
                        .label(t("library.lutris.back"))
                        .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .when(step == Step::Progress, |d| {
                        d.child(
                            Button::new("lutris-cancel-run")
                                .danger()
                                .label(t("library.common.cancel"))
                                .disabled(self.finishing)
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                    })
                    .when(step != Step::Progress, |d| {
                        d.child(
                            Button::new("lutris-close")
                                .ghost()
                                .label(if step == Step::Done {
                                    t("library.lutris.close")
                                } else {
                                    t("library.common.cancel")
                                })
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                    })
                    .when(
                        matches!(
                            step,
                            Step::Version | Step::Destination | Step::Files | Step::Consent
                        ),
                        |d| {
                            d.child(
                                Button::new("lutris-next")
                                    .primary()
                                    .when(step == Step::Consent, |b| b.icon(IconName::Download))
                                    .label(next_label)
                                    .disabled(!can_next)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.next(window, cx)),
                                    ),
                            )
                        },
                    )
                    .when(step == Step::Failed && self.last_install.is_some(), |d| {
                        d.child(
                            Button::new("lutris-review")
                                .outline()
                                .label(t("library.lutris.failed.review"))
                                .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                        )
                        .child(
                            Button::new("lutris-retry")
                                .primary()
                                .icon(IconName::RotateCcw)
                                .label(t("library.lutris.failed.retry"))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.retry(window, cx)),
                                ),
                        )
                    })
                    .when(step == Step::Done, |d| {
                        let id = self.done.as_ref().map(|d| d.0.clone());
                        d.child(
                            Button::new("lutris-open-game")
                                .outline()
                                .label(t("library.lutris.done.open"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    if let Some(id) = &id {
                                        navigate(Route::Game(id.clone()), cx);
                                    }
                                }),
                        )
                        .child(
                            Button::new("lutris-play")
                                .primary()
                                .icon(IconName::Play)
                                .label(t("library.lutris.done.play"))
                                .on_click(cx.listener(|this, _, window, cx| this.play(window, cx))),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for LutrisDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = match self.step {
            Step::Find => t("library.lutris.step.find"),
            Step::Version => t("library.lutris.step.version"),
            Step::Destination => t("library.lutris.step.destination"),
            Step::Files => t("library.lutris.step.files"),
            Step::Consent => t("library.lutris.step.consent"),
            Step::Progress => t("library.lutris.step.progress"),
            Step::Done => t("library.lutris.step.done"),
            Step::Failed => t("library.lutris.step.failed"),
        };
        let body = match self.step {
            Step::Find => self.render_find(cx),
            Step::Version => self.render_version(cx),
            Step::Destination => self.render_destination(cx),
            Step::Files => self.render_files(cx),
            Step::Consent => self.render_consent(cx),
            Step::Progress => self.render_progress(cx),
            Step::Done => self.render_done(cx),
            Step::Failed => self.render_failed(cx),
        };
        v_flex()
            .id("lutris-dialog")
            .gap_4()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(heading),
            )
            .child(body)
            .when_some(self.error.clone(), |d, e| {
                d.child(Alert::error("lutris-error", e))
            })
            .child(self.render_footer(cx))
    }
}
