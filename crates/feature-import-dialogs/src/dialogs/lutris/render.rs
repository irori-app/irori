use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
use irori_core::util::format_bytes;
use irori_scripts::{NativeLauncher, ScriptError, consent};
use irori_services_prefixes::scripts::{autosetup_store_name, script_context};
use irori_ui::components::{
    HeroStatusCard, Pill, PillTone, SectionCard, SettingRow, close_modal_button,
    inline_empty_state, status_banner,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};

use crate::dialogs::{
    CapsuleBtnExt as _, danger_btn, error_xs, footer_bar, ghost_btn, muted_xs, outline_btn,
    primary_btn, spinner_notice, text,
};

use super::state::{Choice, Refusal, Step, files_ready, native_game, refusal};
use super::{LutrisDialog, MAX_RESULTS};

pub(super) fn mono_block(id: &'static str, lines: Vec<String>, cx: &App) -> AnyElement {
    let (c, theme) = (UiColors::of(cx), cx.theme());
    v_flex()
        .id(id)
        .w_full()
        .max_h(rems(12.))
        .overflow_y_scroll()
        .p_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(c.border)
        .bg(c.muted_bg)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .children(lines.into_iter().map(|l| div().min_w_0().child(l)))
        .into_any_element()
}

pub(super) fn banner(
    id: &'static str,
    icon: IconName,
    tone: PillTone,
    msg: SharedString,
    cx: &App,
) -> AnyElement {
    status_banner(ElementId::Name(id.into()), icon, tone, msg, None, cx)
}

pub(super) fn hero(
    debug_id: Option<&'static str>,
    icon: IconName,
    tone: PillTone,
    title: SharedString,
    subtitle: Option<SharedString>,
) -> HeroStatusCard {
    let mut card = HeroStatusCard::new(icon, title);
    card.debug_id = debug_id.map(Into::into);
    card.tone = tone;
    card.subtitle = subtitle;
    card
}

pub(super) fn sec(
    title: SharedString,
    desc: Option<SharedString>,
    first: bool,
    padded: bool,
    rows: Vec<AnyElement>,
) -> AnyElement {
    SectionCard::new()
        .first(first)
        .title(title)
        .opt_description(desc)
        .padded(padded)
        .rows(rows)
        .into_any_element()
}

fn input_action_row(input: &Entity<InputState>, btn: impl IntoElement) -> Div {
    h_flex()
        .gap_2()
        .child(div().flex_1().min_w_0().child(Input::new(input)))
        .child(btn)
}

fn choice_problem(choice: &Choice) -> Option<SharedString> {
    match &choice.script {
        Err(ScriptError::PreferNative { launcher }) => {
            let name = match launcher {
                NativeLauncher::EpicGames => "Epic Games Launcher",
                NativeLauncher::EaApp => "EA app",
                NativeLauncher::UbisoftConnect => "Ubisoft Connect",
            };
            Some(t_args(
                "library.lutris.version.prefer_native",
                &[("launcher", name)],
            ))
        }
        Err(e) => Some(t_args(
            "library.lutris.version.refused",
            &[("error", &e.to_string())],
        )),
        Ok(script) => match refusal(script)? {
            Refusal::NeedsGame(g) => {
                Some(t_args("library.lutris.version.needs_game", &[("game", &g)]))
            }
            Refusal::Runner(r) => Some(t_args("library.lutris.version.runner", &[("runner", &r)])),
        },
    }
}

fn result_detail(game: &irori_scripts::GameResult) -> SharedString {
    let mut parts: Vec<String> = game.year.map(|y| y.to_string()).into_iter().collect();
    if !game.platforms.is_empty() {
        parts.push(game.platforms.join(", "));
    }
    let scripts = if game.installers == 1 {
        t("library.lutris.find.scripts_one")
    } else {
        t_args(
            "library.lutris.find.scripts_other",
            &[("count", &game.installers.to_string())],
        )
    };
    parts.push(scripts.to_string());
    parts.join(" · ").into()
}

fn choice_facts(choice: &Choice) -> SharedString {
    let mut facts = vec![
        t_args(
            "library.lutris.version.runner_name",
            &[("runner", &choice.runner)],
        )
        .to_string(),
    ];
    if let Some(a) = &choice.author {
        facts.push(t_args("library.lutris.version.by", &[("author", a)]).to_string());
    }
    facts.extend(choice.date.clone());
    facts.join(" · ").into()
}

impl LutrisDialog {
    fn select_choice(&mut self, ix: usize, enabled: bool, cx: &mut Context<Self>) {
        if enabled {
            self.s.selected = Some(ix);
            cx.notify();
        }
    }

    fn render_find(&self, cx: &mut Context<Self>) -> AnyElement {
        let results = self.s.results.as_deref().unwrap_or(&[]);
        let shown = results.len().min(MAX_RESULTS);
        let rows: Vec<AnyElement> = results
            .iter()
            .take(MAX_RESULTS)
            .enumerate()
            .map(|(ix, g)| {
                let (slug, name) = (g.slug.clone(), g.name.clone());
                Button::new(("lutris-result", ix))
                    .ghost()
                    .w_full()
                    .h_auto()
                    .py_1()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .child(div().text_sm().truncate().w_full().child(g.name.clone()))
                            .child(muted_xs(result_detail(g), cx).truncate().w_full()),
                    )
                    .on_click(cx.listener(move |t, _, w, cx| {
                        t.open_game(slug.clone(), name.clone(), w, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let search = primary_btn(
            "lutris-search",
            t("library.lutris.find.search"),
            cx.listener(|t, _, w, cx| t.search(w, cx)),
        )
        .with_icon(IconName::Search)
        .with_disabled(self.s.searching)
        .with_loading(self.s.searching);
        let open_file = outline_btn(
            "lutris-open-file",
            t("library.lutris.find.open_file"),
            cx.listener(|t, _, w, cx| t.open_file(w, cx)),
        )
        .with_icon(IconName::FolderOpen)
        .with_loading(self.s.loading);
        let empty = self.s.results.is_some() && rows.is_empty() && !self.s.searching;
        v_flex()
            .gap_3()
            .child(div().text_sm().child(t("library.lutris.find.intro")))
            .child(input_action_row(&self.query, search))
            .when(empty, |d| {
                d.child(inline_empty_state(
                    IconName::Search,
                    t("library.lutris.find.no_results"),
                    None,
                    cx,
                ))
            })
            .when(!rows.is_empty(), |d| {
                d.child(
                    v_flex()
                        .id("lutris-results")
                        .max_h(rems(18.))
                        .overflow_y_scroll()
                        .children(rows),
                )
            })
            .when(shown == MAX_RESULTS, |d| {
                d.child(muted_xs(t("library.lutris.find.narrow"), cx))
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(open_file)
                    .child(muted_xs(t("library.lutris.find.file_hint"), cx).flex_1()),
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
        let native = native_game(
            &script.info.name,
            models(cx).library.read(cx).snapshot.games.iter(),
        );
        let store = match (&native, autosetup) {
            (Some(id), _) => irori_ui::i18n::runner_name(&id.runner).to_string(),
            (None, Some(s)) => autosetup_store_name(s).to_string(),
            (None, None) => return None,
        };
        let label = if native.is_some() {
            t("library.lutris.native.open_game")
        } else {
            t("library.lutris.native.open_accounts")
        };
        let open = outline_btn("lutris-native-open", label, move |_, w, cx| {
            w.close_dialog(cx);
            match &native {
                Some(id) => navigate(Route::Game(id.clone()), cx),
                None => navigate(Route::Stores, cx),
            }
        })
        .with_icon(IconName::ExternalLink);
        let mut card = hero(
            Some("lutris-native"),
            IconName::Info,
            PillTone::Info,
            t("library.lutris.native.title"),
            Some(t_args(
                "library.lutris.native.body",
                &[("title", &script.info.name), ("store", &store)],
            )),
        );
        card.actions.push(open.into_any_element());
        Some(card.into_any_element())
    }

    fn render_choice_row(&self, ix: usize, choice: &Choice, cx: &mut Context<Self>) -> AnyElement {
        let (c, radius, ring) = (UiColors::of(cx), cx.theme().radius, cx.theme().ring);
        let problem = choice_problem(choice);
        let (selected, enabled) = (self.s.selected == Some(ix), problem.is_none());
        let header = h_flex()
            .gap_2()
            .child(
                Checkbox::new(("lutris-pick", ix))
                    .checked(selected)
                    .on_click(cx.listener(move |t, _, _, cx| t.select_choice(ix, enabled, cx))),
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
            .child(Pill::neutral(choice.runner.clone().into()));
        v_flex()
            .id(("lutris-choice", ix))
            .gap_1()
            .p_3()
            .rounded(radius)
            .border_1()
            .border_color(if selected { ring } else { c.border })
            .when(enabled, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |t, _, _, cx| t.select_choice(ix, enabled, cx)))
            })
            .child(header)
            .child(muted_xs(choice_facts(choice), cx).truncate())
            .when_some(choice.description.clone(), |d, t| {
                d.child(div().text_xs().min_w_0().child(t))
            })
            .when_some(choice.notes.clone(), |d, t| d.child(muted_xs(t.into(), cx)))
            .when_some(problem, |d, p| d.child(error_xs(p, cx).min_w_0()))
            .into_any_element()
    }

    fn render_version(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = self
            .s
            .game
            .as_ref()
            .map(|g| g.1.clone())
            .unwrap_or_default();
        let rows: Vec<AnyElement> = self
            .s
            .choices
            .iter()
            .enumerate()
            .map(|(ix, c)| self.render_choice_row(ix, c, cx))
            .collect();
        let header = h_flex()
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
            .when_some(self.s.page_url.clone(), |d, page| {
                d.child(
                    Link::new("lutris-page")
                        .href(page)
                        .child(t("library.lutris.version.page")),
                )
            });
        let empty = !self.s.loading && rows.is_empty() && self.s.error.is_none();
        v_flex()
            .gap_3()
            .child(header)
            .child(muted_xs(t("library.lutris.version.attribution"), cx))
            .children(self.render_native_banner(cx))
            .when(self.s.loading, |d| {
                d.child(spinner_notice(t("library.lutris.version.loading"), cx))
            })
            .when(empty, |d| {
                d.child(inline_empty_state(
                    IconName::Info,
                    t("library.lutris.version.none"),
                    None,
                    cx,
                ))
            })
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
        let browse = outline_btn(
            "lutris-destination-browse",
            t("library.common.browse"),
            cx.listener(|t, _, w, cx| t.browse_destination(w, cx)),
        )
        .with_icon(IconName::FolderOpen);
        v_flex()
            .gap_3()
            .child(div().text_sm().child(t("library.lutris.destination.intro")))
            .child(input_action_row(&self.destination, browse))
            .when_some(self.s.free_space, |d, free| {
                d.child(muted_xs(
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
        let Some(plan) = &self.s.consent else {
            return div().into_any_element();
        };
        let mut cards: Vec<AnyElement> = Vec::new();
        if !plan.user_files.is_empty() {
            let rows = plan
                .user_files
                .iter()
                .enumerate()
                .map(|(ix, f)| {
                    let id = f.file_id.clone();
                    let help = self
                        .s
                        .picked
                        .get(&f.file_id)
                        .map(|p| SharedString::from(p.display().to_string()))
                        .unwrap_or_else(|| t("library.lutris.files.not_chosen"));
                    let btn = outline_btn(
                        ("lutris-file", ix),
                        t("library.lutris.files.choose"),
                        cx.listener(move |t, _, w, cx| t.pick_user_file(id.clone(), w, cx)),
                    )
                    .with_icon(IconName::FolderOpen);
                    SettingRow::new(
                        f.prompt.clone().unwrap_or_else(|| f.file_id.clone()).into(),
                        btn.into_any_element(),
                    )
                    .help(help)
                    .into_any_element()
                })
                .collect();
            cards.push(sec(
                t("library.lutris.files.yours"),
                Some(t("library.lutris.files.yours_hint")),
                true,
                false,
                rows,
            ));
        }
        if !plan.downloads.is_empty() {
            let rows = plan
                .downloads
                .iter()
                .map(|d| {
                    let size = match d.size {
                        Some(sz) => SharedString::from(format_bytes(sz)),
                        None if self.s.probing => t("library.lutris.files.size_checking"),
                        None => t("library.lutris.files.size_unknown"),
                    };
                    SettingRow::new(
                        d.file_id.clone().into(),
                        Pill::neutral(size)
                            .icon(IconName::Download)
                            .into_any_element(),
                    )
                    .help(d.host.clone().into())
                    .into_any_element()
                })
                .collect();
            cards.push(sec(
                t("library.lutris.files.downloads"),
                None,
                false,
                false,
                rows,
            ));
        }
        if !plan.steam_files.is_empty() {
            let rows = plan
                .steam_files
                .iter()
                .map(|s| {
                    muted_xs(
                        t_args(
                            "library.lutris.files.steam",
                            &[("appid", &s.appid), ("path", &s.path)],
                        ),
                        cx,
                    )
                    .into_any_element()
                })
                .collect();
            cards.push(sec(
                t("library.lutris.files.steam_title"),
                None,
                false,
                true,
                rows,
            ));
        }
        v_flex().gap_3().children(cards).into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let (step, plan) = (self.step, self.s.consent.as_ref());
        let can_next = match step {
            Step::Version => self.script().is_some_and(|s| refusal(&s).is_none()),
            Step::Destination => !text(&self.destination, cx).is_empty(),
            Step::Files => plan.is_some_and(|c| files_ready(c, &self.s.picked)),
            Step::Consent => plan.is_some_and(|c| self.s.checks.ready(c)),
            _ => false,
        };
        let back = step
            .back(self.has_files())
            .filter(|_| step != Step::Failed)
            .map(|_| {
                ghost_btn(
                    "lutris-back",
                    t("library.lutris.back"),
                    cx.listener(|t, _, _, cx| t.back(cx)),
                )
                .with_icon(IconName::ArrowLeft)
                .into_any_element()
            });
        let close = |lbl| close_modal_button("lutris-close", lbl);
        let right: Vec<AnyElement> = match step {
            Step::Progress => vec![
                danger_btn(
                    "lutris-cancel-run",
                    t("library.common.cancel"),
                    cx.listener(|t, _, _, cx| t.cancel(cx)),
                )
                .with_disabled(self.s.finishing)
                .into_any_element(),
            ],
            Step::Version | Step::Destination | Step::Files | Step::Consent => {
                let consent = step == Step::Consent;
                let mut next = primary_btn(
                    "lutris-next",
                    if consent {
                        t("library.lutris.consent.install")
                    } else {
                        t("library.lutris.next")
                    },
                    cx.listener(|t, _, w, cx| t.next(w, cx)),
                )
                .with_disabled(!can_next);
                if consent {
                    next = next.with_icon(IconName::Download);
                }
                vec![close(t("library.common.cancel")), next.into_any_element()]
            }
            Step::Failed if self.s.last_install.is_some() => vec![
                close(t("library.common.cancel")),
                outline_btn(
                    "lutris-review",
                    t("library.lutris.failed.review"),
                    cx.listener(|t, _, _, cx| t.back(cx)),
                )
                .into_any_element(),
                primary_btn(
                    "lutris-retry",
                    t("library.lutris.failed.retry"),
                    cx.listener(|t, _, w, cx| t.retry(w, cx)),
                )
                .with_icon(IconName::RotateCcw)
                .into_any_element(),
            ],
            Step::Done => {
                let id = self.s.done.as_ref().map(|d| d.0.clone());
                let open = outline_btn(
                    "lutris-open-game",
                    t("library.lutris.done.open"),
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        if let Some(id) = &id {
                            navigate(Route::Game(id.clone()), cx);
                        }
                    },
                );
                let play = primary_btn(
                    "lutris-play",
                    t("library.lutris.done.play"),
                    cx.listener(|t, _, w, cx| t.play(w, cx)),
                )
                .with_icon(IconName::Play);
                vec![
                    close(t("library.lutris.close")),
                    open.into_any_element(),
                    play.into_any_element(),
                ]
            }
            _ => vec![close(t("library.common.cancel"))],
        };
        footer_bar(back, right, cx).into_any_element()
    }
}

impl Render for LutrisDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, body) = match self.step {
            Step::Find => (t("library.lutris.step.find"), self.render_find(cx)),
            Step::Version => (t("library.lutris.step.version"), self.render_version(cx)),
            Step::Destination => (
                t("library.lutris.step.destination"),
                self.render_destination(cx),
            ),
            Step::Files => (t("library.lutris.step.files"), self.render_files(cx)),
            Step::Consent => (t("library.lutris.step.consent"), self.render_consent(cx)),
            Step::Progress => (t("library.lutris.step.progress"), self.render_progress(cx)),
            Step::Done => (t("library.lutris.step.done"), self.render_done(cx)),
            Step::Failed => (t("library.lutris.step.failed"), self.render_failed(cx)),
        };
        v_flex()
            .id("lutris-dialog")
            .gap_4()
            .child(muted_xs(heading, cx))
            .child(body)
            .when_some(self.s.error.clone(), |d, e| {
                d.child(banner(
                    "lutris-error",
                    IconName::CircleAlert,
                    PillTone::Danger,
                    e,
                    cx,
                ))
            })
            .child(self.render_footer(cx))
    }
}
