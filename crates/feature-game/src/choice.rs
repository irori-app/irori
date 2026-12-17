//! A labelled option for `Select`s whose items are store data (languages,
//! branches, builds, Wine versions, launch options).

use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::component::{IndexPath, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, IntoElement as _, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_ui::backend;
use irori_ui::components::{MatchSaveFn, ModalShellSpec, open_modal_shell};
use irori_ui::theme::UiColors;

/// One option: a stable value and its display title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    value: SharedString,
    title: SharedString,
}

impl Choice {
    pub(crate) fn new(value: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            title: title.into(),
        }
    }
}

impl SelectItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub(crate) type ChoiceSelect = SelectState<Vec<Choice>>;

/// Create a select over `items` with `selected` (by value) chosen.
pub(crate) fn choice_select<V: 'static>(
    items: Vec<Choice>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<ChoiceSelect> {
    let ix = selected
        .and_then(|s| items.iter().position(|c| c.value.as_ref() == s))
        .map(|row| IndexPath::default().row(row));
    cx.new(|cx| SelectState::new(items, ix, window, cx))
}

/// Replace the items of a select and choose `selected` (by value).
pub(crate) fn set_choices(
    select: &Entity<ChoiceSelect>,
    items: Vec<Choice>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let ix = selected
        .and_then(|s| items.iter().position(|c| c.value.as_ref() == s))
        .map(|row| IndexPath::default().row(row));
    select.update(cx, |state, cx| {
        state.set_items(items, window, cx);
        state.set_selected_index(ix, window, cx);
    });
}

/// Open a responsive modal dialog hosting an already-created GPUI view entity.
pub(crate) fn open_entity_modal<V: Render + 'static>(
    title: SharedString,
    width_rems: f32,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    open_modal_shell(
        ModalShellSpec::new(title, width_rems),
        std::rc::Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// Open a side sheet hosting an already-created GPUI view entity.
pub(crate) fn open_entity_sheet<V: Render + 'static>(
    title: SharedString,
    width_rems: f32,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(rems(width_rems))
            .child(view.clone())
    });
}

pub(crate) fn muted_sm(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(crate) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(crate) fn match_save_fn<F>(id: GameId, save: F) -> MatchSaveFn
where
    F: Fn(&irori_services::Backend, &GameId, Option<String>) + Send + Sync + Copy + 'static,
{
    std::rc::Rc::new(move |choice, cx| {
        let (b, id) = (backend(cx), id.clone());
        irori_ui::run(cx, async move {
            let saver = b.clone();
            b.spawn_blocking(move || save(&saver, &id, choice))
                .await
                .map_err(anyhow::Error::from)
        })
    })
}
