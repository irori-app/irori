//! "Play with…" for an emulated game: which emulator (and RetroArch core)
//! plays it, and which installed version. Choices are saved in the game's
//! settings (`iroriEngine`, `iroriEngineVersion`); "Default" follows the
//! system's default emulator.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::GameId;
use irori_engines::{EngineRef, Host, Installation, Origin, RecommendationReason, systems};
use irori_services::EngineStatus;
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, models, navigate, style};
use serde_json::Value;

/// Open "Play with…" for `id`.
pub fn open_play_with_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let dialog = cx.new(|cx| PlayWith::new(id, window, cx));
    let rem = window.rem_size();
    let width = (rem * 34.).min(style::visible_size(window).width - rem * 4.);
    let title = t_args("game.play_with.title", &[("title", &game.title)]);
    window.open_dialog(cx, move |d, _, _| {
        d.title(title.clone()).width(width).child(dialog.clone())
    });
}

struct RowBadges {
    recommended: bool,
    closed_source: bool,
    experimental: bool,
    ready: bool,
    selected: bool,
}

fn recommendation_reason_text(reason: RecommendationReason, system_name: &str) -> SharedString {
    match reason {
        RecommendationReason::Default => t_args(
            "game.play_with.recommended_default",
            &[("system", system_name)],
        ),
        RecommendationReason::Accuracy => t_args(
            "game.play_with.recommended_accuracy",
            &[("system", system_name)],
        ),
        RecommendationReason::Compatibility => t_args(
            "game.play_with.recommended_compatibility",
            &[("system", system_name)],
        ),
        RecommendationReason::Performance => t_args(
            "game.play_with.recommended_performance",
            &[("system", system_name)],
        ),
        RecommendationReason::Features => t_args(
            "game.play_with.recommended_features",
            &[("system", system_name)],
        ),
    }
}

struct PlayWith {
    id: GameId,
    system: String,
    is_exo: bool,
    statuses: Option<Vec<EngineStatus>>,
    _subscriptions: Vec<Subscription>,
}

fn is_exo_game(game: &irori_core::GameInfo) -> bool {
    game.exo_collection.is_some()
        || game.tags.iter().any(|tag| {
            matches!(
                tag.as_str(),
                "eXoDOS"
                    | "eXoWin3x"
                    | "eXoWin9x"
                    | "eXoScummVM"
                    | "eXoDemoscene"
                    | "eXoAppleIIGS"
                    | "eXoDREAMM"
                    | "eXoIF"
                    | "RLP"
            )
        })
}

impl PlayWith {
    fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let game = backend(cx).game(&id);
        let system = game
            .as_ref()
            .and_then(|g| g.system.clone())
            .unwrap_or_default();
        let is_exo = game.as_deref().is_some_and(is_exo_game);
        let settings = models(cx).settings.clone();
        let mut this = Self {
            id,
            system,
            is_exo,
            statuses: None,
            _subscriptions: vec![cx.observe(&settings, |_, _, cx| cx.notify())],
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.engine_statuses().await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(statuses) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.statuses = Some(statuses);
                cx.notify();
            });
        })
        .detach();
    }

    fn set(&self, key: &'static str, value: Option<String>, cx: &mut App) {
        let (b, id) = (backend(cx), self.id.clone());
        drop(b.clone().spawn_blocking(move || {
            b.settings
                .set_game_value(&id, key, value.map(Value::String));
        }));
    }

    fn set_bool(&self, key: &'static str, value: bool, cx: &mut App) {
        let (b, id) = (backend(cx), self.id.clone());
        drop(b.clone().spawn_blocking(move || {
            b.settings
                .set_game_value(&id, key, value.then_some(Value::Bool(true)));
        }));
    }

    fn choose(&self, choice: Option<&EngineRef>, cx: &mut App) {
        self.set("iroriEngine", choice.map(ToString::to_string), cx);
        // A version belongs to one emulator.
        self.set("iroriEngineVersion", None, cx);
    }

    fn render_versions(
        &self,
        status: &EngineStatus,
        pinned: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if status.installations.len() < 2 {
            return None;
        }
        let label = |i: &Installation| -> SharedString {
            match (i.origin, &i.version) {
                (Origin::Managed, Some(v)) => {
                    t_args("game.play_with.version", &[("version", v.as_str())])
                }
                (Origin::Flatpak, _) => t("game.play_with.flatpak"),
                (Origin::Custom, _) => t("game.play_with.custom"),
                _ => t("game.play_with.system"),
            }
        };
        let default_name = status.default_installation().map(label).unwrap_or_default();
        let mut rows = vec![
            Button::new("version-default")
                .small()
                .outline()
                .label(t_args(
                    "game.play_with.version_default",
                    &[("version", &default_name)],
                ))
                .selected(pinned.is_empty())
                .on_click(cx.listener(|this, _, _, cx| this.set("iroriEngineVersion", None, cx)))
                .into_any_element(),
        ];
        for (ix, i) in status.installations.iter().enumerate() {
            let id = i.id();
            rows.push(
                Button::new(SharedString::from(format!("version-{ix}")))
                    .small()
                    .outline()
                    .label(label(i))
                    .selected(pinned == id)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set("iroriEngineVersion", Some(id.clone()), cx)
                    }))
                    .into_any_element(),
            );
        }
        Some(
            v_flex()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .child(t("game.play_with.versions")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(t("game.play_with.versions_help")),
                )
                .child(h_flex().flex_wrap().gap_1().children(rows))
                .into_any_element(),
        )
    }
}

impl Render for PlayWith {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let Some(statuses) = self.statuses.clone() else {
            return v_flex().child(Spinner::new()).into_any_element();
        };
        let settings = backend(cx).settings.game(&self.id);
        let chosen = EngineRef::parse(&settings.engine);
        let default = backend(cx).system_engine(&self.system, &statuses);
        let name = |c: &EngineRef| -> String {
            let Some(m) = irori_engines::engine(&c.engine) else {
                return c.to_string();
            };
            match c.core.as_deref().and_then(|core| m.core(core)) {
                Some(core) => format!("{} · {}", m.name, core.name),
                None => m.name.clone(),
            }
        };
        let plays = |c: &EngineRef| {
            statuses
                .iter()
                .any(|s| s.manifest.id == c.engine && s.plays(c))
        };
        let system = systems::get(&self.system);
        let host = Host::current();
        let has_fp = irori_engines::flatpak::is_available();
        let recommended = system.and_then(|s| s.recommended_engine_for(host, has_fp));
        let row = |label: String, detail: Option<SharedString>, badges: RowBadges| {
            h_flex()
                .gap_3()
                .w_full()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .child(
                            h_flex()
                                .gap_1p5()
                                .flex_wrap()
                                .items_center()
                                .child(div().text_sm().font_medium().truncate().child(label))
                                .when(badges.recommended, |r| {
                                    r.child(
                                        Tag::primary()
                                            .xsmall()
                                            .child(t("game.play_with.recommended")),
                                    )
                                })
                                .when(badges.closed_source, |r| {
                                    r.child(
                                        Tag::secondary()
                                            .xsmall()
                                            .child(t("game.play_with.closed_source")),
                                    )
                                })
                                .when(badges.experimental, |r| {
                                    r.child(
                                        Tag::secondary()
                                            .xsmall()
                                            .child(t("game.play_with.experimental")),
                                    )
                                }),
                        )
                        .when_some(detail, |d, detail| {
                            d.child(div().text_xs().text_color(muted).truncate().child(detail))
                        }),
                )
                .when(!badges.ready, |d| {
                    d.child(
                        Tag::secondary()
                            .xsmall()
                            .flex_shrink_0()
                            .child(t("game.play_with.not_installed")),
                    )
                })
                .when(badges.selected, |d| {
                    d.child(
                        Tag::info()
                            .xsmall()
                            .flex_shrink_0()
                            .child(t("game.play_with.chosen")),
                    )
                })
        };
        let mut items: Vec<AnyElement> = vec![
            Button::new("choice-default")
                .ghost()
                .w_full()
                .selected(chosen.is_none())
                .child(row(
                    t("game.play_with.default").to_string(),
                    default.as_ref().map(|d| SharedString::from(name(d))),
                    RowBadges {
                        recommended: false,
                        closed_source: false,
                        experimental: false,
                        ready: default.as_ref().is_none_or(plays),
                        selected: chosen.is_none(),
                    },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.choose(None, cx)))
                .into_any_element(),
        ];
        for (ix, c) in irori_engines::choices_for(&self.system)
            .into_iter()
            .enumerate()
        {
            let selected = chosen.as_ref() == Some(&c);
            let ready = plays(&c);
            let manifest = irori_engines::engine(&c.engine);
            let is_recommended = recommended.as_ref() == Some(&c);
            let closed_source = manifest.as_deref().is_some_and(|m| m.is_closed_source());
            let experimental = manifest.as_deref().is_some_and(|m| m.experimental);
            let license = c
                .core
                .as_deref()
                .and_then(|cid| manifest.as_deref()?.core(cid))
                .map(|core| core.license.as_str())
                .or_else(|| manifest.as_deref().map(|m| m.license.as_str()))
                .filter(|l| !l.is_empty());
            let detail = match (is_recommended.then_some(system).flatten(), license) {
                (Some(sys), Some(lic)) => {
                    let reason =
                        recommendation_reason_text(sys.recommendation_reason_for(&c), &sys.name);
                    Some(SharedString::from(format!("{reason} · {lic}")))
                }
                (Some(sys), None) => Some(recommendation_reason_text(
                    sys.recommendation_reason_for(&c),
                    &sys.name,
                )),
                (None, Some(lic)) => Some(SharedString::from(lic.to_string())),
                (None, None) => None,
            };
            let choice = c.clone();
            items.push(
                Button::new(SharedString::from(format!("choice-{ix}")))
                    .ghost()
                    .w_full()
                    .selected(selected)
                    .child(row(
                        name(&c),
                        detail,
                        RowBadges {
                            recommended: is_recommended,
                            closed_source,
                            experimental,
                            ready,
                            selected,
                        },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(Some(&choice), cx)))
                    .into_any_element(),
            );
        }
        let versions = chosen
            .as_ref()
            .or(default.as_ref())
            .and_then(|c| statuses.iter().find(|s| s.manifest.id == c.engine))
            .cloned()
            .and_then(|s| self.render_versions(&s, &settings.engine_version, cx));
        let exo_script = self.is_exo.then(|| {
            let enabled = settings.exo_use_native_script;
            v_flex()
                .gap_1()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    Checkbox::new("exo-native-script")
                        .label(t("game.play_with.exo_native_script"))
                        .checked(enabled)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_bool("iroriExoUseNativeScript", *checked, cx);
                        })),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("game.play_with.exo_native_script_help")),
                )
                .into_any_element()
        });
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("game.play_with.description")),
            )
            .child(v_flex().gap_1().children(items))
            .children(versions)
            .children(exo_script)
            .child(
                h_flex().justify_end().child(
                    Button::new("open-emulators")
                        .ghost()
                        .small()
                        .icon(IconName::Joystick)
                        .label(t("game.play_with.manage"))
                        .on_click(|_, window, cx| {
                            window.close_dialog(cx);
                            navigate(Route::Emulators, cx);
                        }),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use irori_engines::RecommendationReason;

    use super::recommendation_reason_text;

    #[test]
    fn recommendation_reason_text_covers_all_variants() {
        crate::i18n::register();
        for reason in [
            RecommendationReason::Default,
            RecommendationReason::Accuracy,
            RecommendationReason::Compatibility,
            RecommendationReason::Performance,
            RecommendationReason::Features,
        ] {
            let text = recommendation_reason_text(reason, "Sega Saturn");
            assert!(
                text.contains("Sega Saturn"),
                "missing system name in {text:?} for {reason:?}"
            );
            assert!(
                !text.contains("{system}"),
                "unexpanded placeholder in {text:?} for {reason:?}"
            );
        }
    }
}
