//! Pure presentational Google Drive sync controls shared across desktop
//! Settings and first-run Onboarding.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};

use super::action_button::{CapsuleBtn, CapsuleBtnExt as _};
use super::brand::{GoogleMark, google_sign_in_button};
use super::form_controls::ToggleFn;
use super::setting_row::capsule_input_shell;
use super::settings_widgets::{
    ClickHandler, disclosure_row, muted, neutral_pill_tag,
    settings_label_with_tooltip as label_with_tooltip,
};
use crate::surface::hairline_color;

fn input_box(state: &Entity<InputState>, id: &'static str, label: SharedString, cx: &App) -> Div {
    let input = Input::new(state).id(id).appearance(false);
    capsule_input_shell(cx).child(input.aria_label(label).w_full())
}

fn status_row(
    icon: AnyElement,
    text: SharedString,
    subtle: bool,
    color: Option<Hsla>,
    cx: &App,
) -> Div {
    let label = div().flex_1().min_w_0().truncate().child(text);
    let label = if let Some(col) = color {
        label.text_sm().font_medium().text_color(col)
    } else if subtle {
        label.text_xs().text_color(cx.theme().muted_foreground)
    } else {
        label.text_sm().font_medium()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(icon)
        .child(label)
}

fn action_row(left: impl IntoElement, right: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(left)
        .child(div().flex_shrink_0().child(right))
}

/// Waiting-for-browser row with `Open again` and `Cancel` actions.
pub fn gdrive_waiting_row(
    waiting_label: SharedString,
    reopen_label: SharedString,
    cancel_label: SharedString,
    on_reopen: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted_fg = cx.theme().muted_foreground;
    let waiting = status_row(
        Icon::new(IconName::ExternalLink)
            .small()
            .flex_shrink_0()
            .text_color(muted_fg)
            .into_any_element(),
        waiting_label,
        true,
        None,
        cx,
    );
    let reopen = CapsuleBtn::outline("sync-gdrive-reopen", reopen_label)
        .debug("sync-gdrive-reopen")
        .btn_icon(IconName::ExternalLink)
        .on_press(on_reopen);
    let cancel = CapsuleBtn::ghost("sync-gdrive-cancel", cancel_label)
        .btn_icon(IconName::X)
        .on_press(on_cancel);
    div()
        .w_full()
        .debug_selector(|| "sync-gdrive-signed-out".into())
        .child(
            action_row(
                waiting,
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(reopen)
                    .child(cancel),
            )
            .debug_selector(|| "sync-gdrive-waiting".into()),
        )
        .into_any_element()
}

/// Properties for [`gdrive_expired_row`].
pub struct GDriveExpiredProps {
    pub expired_label: SharedString,
    pub reconnect_label: SharedString,
    pub sign_out_label: SharedString,
    pub warn_fg: Hsla,
    pub oauth_configured: bool,
    pub signing_out: bool,
    pub on_reconnect: ClickHandler,
    pub on_sign_out: ClickHandler,
}

/// Expired-session warning row with `Sign in again` CTA and `Sign out` action.
pub fn gdrive_expired_row(props: GDriveExpiredProps, cx: &App) -> AnyElement {
    let warn = status_row(
        Icon::new(IconName::TriangleAlert)
            .small()
            .flex_shrink_0()
            .text_color(props.warn_fg)
            .into_any_element(),
        props.expired_label,
        false,
        Some(props.warn_fg),
        cx,
    );
    let reconnect = google_sign_in_button(
        "sync-gdrive-reconnect",
        "sync-gdrive-reconnect",
        props.reconnect_label,
        !props.oauth_configured,
        false,
        props.on_reconnect,
        cx,
    );
    let sign_out = CapsuleBtn::ghost("sync-gdrive-sign-out", props.sign_out_label)
        .btn_icon(IconName::LogOut)
        .busy(props.signing_out)
        .on_press(props.on_sign_out);
    div()
        .w_full()
        .debug_selector(|| "sync-gdrive-expired".into())
        .child(action_row(
            warn,
            h_flex()
                .gap_2()
                .items_center()
                .child(reconnect)
                .child(sign_out),
        ))
        .into_any_element()
}

/// Connected account status row with Google mark and `Sign out` action.
pub fn gdrive_signed_in_row(
    status_label: SharedString,
    sign_out_label: SharedString,
    signing_out: bool,
    on_sign_out: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let status = status_row(
        GoogleMark::new(rems(1.05)).into_any_element(),
        status_label,
        false,
        None,
        cx,
    );
    let sign_out = CapsuleBtn::ghost("sync-gdrive-sign-out", sign_out_label)
        .btn_icon(IconName::LogOut)
        .busy(signing_out)
        .on_press(on_sign_out);
    div()
        .w_full()
        .debug_selector(|| "sync-gdrive-signed-in".into())
        .child(action_row(status, sign_out))
        .into_any_element()
}

/// Signed-out row with Google mark, info tooltip, and unified `Continue with Google` CTA.
pub fn gdrive_signed_out_row(
    account_label: SharedString,
    hint: SharedString,
    continue_label: SharedString,
    oauth_configured: bool,
    on_sign_in: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let sign_in = google_sign_in_button(
        "sync-gdrive-sign-in",
        "sync-gdrive-sign-in",
        continue_label,
        !oauth_configured,
        false,
        on_sign_in,
        cx,
    );
    let acct_lbl = h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(GoogleMark::new(rems(1.1)))
        .child(label_with_tooltip(
            account_label,
            Some((SharedString::new_static("sync-gdrive-hint"), hint)),
            cx.theme().muted_foreground,
        ));
    div()
        .w_full()
        .debug_selector(|| "sync-gdrive-signed-out".into())
        .child(action_row(acct_lbl, sign_in))
        .into_any_element()
}

/// 1-step post-login cloud copy selection shown once after a fresh sign-in
/// when all cloud copy modes are still `Off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostLoginCopyPicker {
    pub backups: bool,
    pub saves: bool,
    pub screenshots: bool,
}

impl Default for PostLoginCopyPicker {
    fn default() -> Self {
        Self {
            backups: true,
            saves: false,
            screenshots: false,
        }
    }
}

/// One switch item inside [`gdrive_post_login_picker`].
pub struct GDriveCopyOption {
    pub id: &'static str,
    pub label: SharedString,
    pub size_badge: Option<SharedString>,
    pub checked: bool,
    pub on_toggle: ToggleFn,
}

/// Properties for [`gdrive_post_login_picker`].
pub struct GDrivePostLoginPickerProps {
    pub title: SharedString,
    pub items: Vec<GDriveCopyOption>,
    pub quota_note: SharedString,
    pub apply_label: SharedString,
    pub skip_label: SharedString,
    pub on_apply: ClickHandler,
    pub on_skip: ClickHandler,
}

/// Flat hairline 1-step post-login copy checklist shown once after a fresh sign-in.
pub fn gdrive_post_login_picker(props: GDrivePostLoginPickerProps, cx: &App) -> AnyElement {
    let hairline = hairline_color(cx);
    let mut list = v_flex()
        .w_full()
        .border_t_1()
        .border_color(hairline)
        .debug_selector(|| "sync-gdrive-post-login".into())
        .child(
            div()
                .w_full()
                .px_4()
                .pt_3()
                .pb_2()
                .text_sm()
                .font_semibold()
                .child(props.title),
        );
    for item in props.items {
        let badge = item
            .size_badge
            .map(|text| neutral_pill_tag(text, cx).into_any_element());
        let on_toggle = item.on_toggle;
        list = list.child(
            h_flex()
                .w_full()
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(div().text_sm().truncate().child(item.label.clone()))
                        .children(badge),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || item.id.into())
                        .child(
                            Switch::new(item.id)
                                .checked(item.checked)
                                .accessibility_label(item.label)
                                .on_change(move |on, w, cx| on_toggle(on, w, cx)),
                        ),
                ),
        );
    }
    let apply = CapsuleBtn::primary("sync-gdrive-apply-copies", props.apply_label)
        .debug("sync-gdrive-apply-copies")
        .btn_icon(IconName::Check)
        .on_press(props.on_apply);
    let not_now = CapsuleBtn::ghost("sync-gdrive-skip-copies", props.skip_label)
        .debug("sync-gdrive-skip-copies")
        .on_press(props.on_skip);
    list.child(
        v_flex()
            .w_full()
            .px_4()
            .py_2p5()
            .gap_2()
            .border_t_1()
            .border_color(hairline)
            .child(muted(props.quota_note, cx))
            .child(h_flex().gap_2().items_center().child(apply).child(not_now)),
    )
    .into_any_element()
}

/// Inputs and labels for [`gdrive_advanced_section`].
pub struct GDriveAdvancedProps<'a> {
    pub title: SharedString,
    pub summary: Option<SharedString>,
    pub expanded: bool,
    pub folder_label: SharedString,
    pub folder_hint: SharedString,
    pub folder: &'a Entity<InputState>,
    pub client_id_label: SharedString,
    pub client_id: &'a Entity<InputState>,
    pub client_secret_label: SharedString,
    pub client_secret: &'a Entity<InputState>,
    pub oauth_help: Option<SharedString>,
    pub import_json_label: SharedString,
    pub save_label: SharedString,
    pub clear_label: SharedString,
    pub id_empty: bool,
    pub saving_oauth: bool,
    pub has_custom: bool,
    pub on_toggle: ClickHandler,
    pub on_import_json: ClickHandler,
    pub on_save: ClickHandler,
    pub on_clear: ClickHandler,
}

/// Collapsed `Advanced` disclosure containing Drive subfolder + BYOK OAuth + `Import JSON`.
pub fn gdrive_advanced_section(props: GDriveAdvancedProps<'_>, cx: &App) -> AnyElement {
    let hairline = hairline_color(cx);
    let disc = disclosure_row(
        "sync-gdrive-byok-disclosure",
        Some(IconName::Settings2),
        props.title,
        props.summary,
        props.expanded,
        cx,
        props.on_toggle,
    );
    let mut col = v_flex().w_full().border_t_1().border_color(hairline).child(
        div()
            .w_full()
            .debug_selector(|| "sync-gdrive-byok-disclosure".into())
            .child(disc),
    );
    if props.expanded {
        let folder_row = v_flex()
            .w_full()
            .gap_1()
            .child(label_with_tooltip(
                props.folder_label.clone(),
                Some((
                    SharedString::new_static("sync-gdrive-folder-hint"),
                    props.folder_hint,
                )),
                cx.theme().muted_foreground,
            ))
            .child(input_box(props.folder, "sync-gdrive-folder", props.folder_label, cx).w_full());
        let import_btn = CapsuleBtn::outline("sync-gdrive-import-json", props.import_json_label)
            .debug("sync-gdrive-import-json")
            .btn_icon(IconName::FolderOpen)
            .off(props.saving_oauth)
            .on_press(props.on_import_json);
        let save = CapsuleBtn::outline("sync-gdrive-oauth-save", props.save_label)
            .btn_icon(IconName::Check)
            .busy(props.saving_oauth)
            .off(props.id_empty)
            .on_press(props.on_save);
        let buttons = h_flex()
            .gap_1p5()
            .items_center()
            .flex_shrink_0()
            .child(import_btn)
            .child(save)
            .when(props.has_custom, |row| {
                let clear = CapsuleBtn::ghost("sync-gdrive-oauth-clear", props.clear_label)
                    .off(props.saving_oauth)
                    .on_press(props.on_clear);
                row.child(clear)
            });
        let id_in = input_box(
            props.client_id,
            "sync-gdrive-client-id",
            props.client_id_label,
            cx,
        )
        .flex_1()
        .min_w_40();
        let sec_in = input_box(
            props.client_secret,
            "sync-gdrive-client-secret",
            props.client_secret_label,
            cx,
        )
        .flex_1()
        .min_w_40();
        let mut fields = v_flex()
            .w_full()
            .px_4()
            .pb_3()
            .pt_2()
            .gap_2p5()
            .debug_selector(|| "sync-gdrive-byok-fields".into())
            .child(folder_row);
        if let Some(help) = props.oauth_help {
            fields = fields.child(muted(help, cx));
        }
        let row = h_flex().w_full().gap_2().flex_wrap().items_center();
        col = col.child(fields.child(row.child(id_in).child(sec_in).child(buttons)));
    }
    col.into_any_element()
}

/// Labelled device-name text input row inside the Sync connection card.
pub fn sync_text_field_control(
    state: &Entity<InputState>,
    id: &'static str,
    aria: SharedString,
    cx: &App,
) -> AnyElement {
    capsule_input_shell(cx)
        .w_64()
        .max_w_full()
        .child(
            Input::new(state)
                .id(id)
                .appearance(false)
                .aria_label(aria)
                .w_full(),
        )
        .into_any_element()
}

/// Switch control wrapped with an optional debug selector for Sync rows.
pub fn sync_switch_control(
    id: &'static str,
    checked: bool,
    aria: SharedString,
    debug: bool,
    on_toggle: ToggleFn,
) -> AnyElement {
    let sw = Switch::new(id)
        .checked(checked)
        .accessibility_label(aria)
        .on_change(move |on, w, cx| on_toggle(on, w, cx));
    if debug {
        div()
            .debug_selector(move || id.into())
            .child(sw)
            .into_any_element()
    } else {
        sw.into_any_element()
    }
}

/// Properties for [`sync_sideloads_header_actions`].
pub struct SideloadHeaderActions {
    pub dismissed: usize,
    pub pending_len: usize,
    pub adding_all: bool,
    pub busy: bool,
    pub show_hidden_label: SharedString,
    pub add_all_label: SharedString,
    pub on_restore: ClickHandler,
    pub on_add_all: ClickHandler,
}

/// Action bar for the Sync sideloads header (`Show hidden` + `Add all`).
pub fn sync_sideloads_header_actions(props: SideloadHeaderActions) -> AnyElement {
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    let mut actions = h_flex().gap_1p5().items_center().flex_wrap();
    if props.dismissed > 0 {
        actions = actions.child(
            Button::new("sync-sideloads-show-hidden")
                .ghost()
                .xsmall()
                .rounded(super::pill::CAPSULE_RADIUS)
                .icon(IconName::Eye)
                .label(props.show_hidden_label)
                .on_click(props.on_restore),
        );
    }
    if props.pending_len >= 2 {
        actions = actions.child(
            Button::new("sync-sideloads-add-all")
                .outline()
                .xsmall()
                .rounded(super::pill::CAPSULE_RADIUS)
                .icon(IconName::Plus)
                .label(props.add_all_label)
                .loading(props.adding_all)
                .disabled(props.busy)
                .on_click(props.on_add_all),
        );
    }
    actions.into_any_element()
}

/// Callback invoked when choosing a copy kind from a device's bring-back menu.
pub type BringBackItemFn = std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Trailing dropdown menu button for restoring cloud copies from another device.
pub fn sync_bring_back_menu(
    row: usize,
    label: SharedString,
    device_bringing: bool,
    disabled: bool,
    items: Vec<(SharedString, IconName)>,
    on_pick: BringBackItemFn,
) -> AnyElement {
    use gpui_kit::Anchor;
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::button::Button;
    use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
    let btn = Button::new(("copies-bring-menu", row))
        .outline()
        .xsmall()
        .rounded(super::pill::CAPSULE_RADIUS)
        .icon(IconName::CloudDownload)
        .label(label)
        .dropdown_caret(!device_bringing)
        .loading(device_bringing)
        .disabled(disabled);
    if disabled {
        btn.into_any_element()
    } else {
        btn.dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
            for (ix, (item_label, icon)) in items.iter().enumerate() {
                let on_pick = std::rc::Rc::clone(&on_pick);
                menu = menu.item(
                    PopupMenuItem::new(item_label.clone())
                        .icon(*icon)
                        .on_click(move |_, w, cx| on_pick(ix, w, cx)),
                );
            }
            menu
        })
        .into_any_element()
    }
}

/// Extra-small outline capsule action button with icon, loading, and disabled states.
pub fn sync_outline_xs_btn(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    loading: bool,
    disabled: bool,
    on_click: ClickHandler,
) -> AnyElement {
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::button::Button;
    Button::new(id)
        .outline()
        .xsmall()
        .rounded(super::pill::CAPSULE_RADIUS)
        .icon(icon)
        .label(label)
        .loading(loading)
        .disabled(disabled)
        .on_click(on_click)
        .into_any_element()
}

/// Top caption + info tooltip header for the Sync settings tab.
pub fn sync_overview_header(
    title: SharedString,
    tip_id: &'static str,
    tip: SharedString,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .pb_1()
        .gap_1()
        .items_center()
        .child(crate::style::caption(title, cx))
        .child(crate::tooltip::info_tip(tip_id, tip, cx))
}

/// Card container for Sync sideloads (empty message, plain list, or bounded scroll list).
pub fn sync_sideloads_card(
    total_rows: usize,
    empty_label: SharedString,
    rows: Div,
    cx: &App,
) -> Div {
    let muted_fg = cx.theme().muted_foreground;
    if total_rows == 0 {
        super::settings_widgets::group_panel(cx).child(
            div()
                .px_4()
                .py_3()
                .text_sm()
                .text_color(muted_fg)
                .child(empty_label),
        )
    } else if total_rows > 12 {
        super::settings_widgets::group_panel(cx).child(crate::style::max_h_scroll(
            "sync-sideloads-scroll",
            rems(26.0),
            rows,
        ))
    } else {
        super::settings_widgets::group_panel(cx).child(rows)
    }
}

/// Card container for Sync devices (empty message, rows, and optional no-copies note).
pub fn sync_devices_card(
    rows: Vec<Div>,
    empty_label: SharedString,
    footer_note: Option<SharedString>,
    cx: &App,
) -> Div {
    let muted_fg = cx.theme().muted_foreground;
    let hairline = hairline_color(cx);
    let mut card = super::settings_widgets::group_panel(cx);
    if rows.is_empty() {
        card = card.child(
            div()
                .px_4()
                .py_3()
                .text_sm()
                .text_color(muted_fg)
                .child(empty_label),
        );
    } else {
        for row in rows {
            card = card.child(row);
        }
        if let Some(note) = footer_note {
            card = card.child(
                div()
                    .px_4()
                    .py_2p5()
                    .border_t_1()
                    .border_color(hairline)
                    .text_xs()
                    .text_color(muted_fg)
                    .child(note),
            );
        }
    }
    card
}
