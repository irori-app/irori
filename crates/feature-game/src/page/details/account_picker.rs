//! Account switcher pill and details row for multi-account games.

use super::*;

impl GamePage {
    /// Capsule dropdown to switch which signed-in account runs or installs this
    /// game. Returns `None` when fewer than two signed-in accounts apply, so
    /// single-account games stay completely uncluttered.
    pub(in crate::page) fn render_account_switcher_pill(
        &self,
        game: &GameInfo,
        id: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !(self.id.runner.manages_installs() || self.id.runner == Runner::Steam) {
            return None;
        }
        let store = backend(cx).store(&self.id.runner)?;
        let acc = store.game_account(&self.id.app_name)?;
        self.build_account_switcher_button(game, &store, &acc, id, compact, cx)
    }

    fn build_account_switcher_button(
        &self,
        game: &GameInfo,
        store: &irori_settings_schema::DynStore,
        acc: &irori_core::UserInfo,
        id: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let can_switch = self.id.runner == Runner::Steam || !game.is_installed;
        let owners = store.game_owners();
        let owner_ids = owners.get(self.id.app_name.as_ref());
        let signed_in: Vec<irori_core::StoreAccount> = store
            .accounts()
            .into_iter()
            .filter(|a| a.signed_in)
            .collect();
        let choices: Vec<irori_core::StoreAccount> = match owner_ids {
            Some(ids) if !ids.is_empty() => signed_in
                .into_iter()
                .filter(|a| ids.iter().any(|id| id == &a.account_id))
                .collect(),
            _ if self.id.runner == Runner::Steam => signed_in,
            _ => Vec::new(),
        };
        if !can_switch || choices.len() < 2 {
            return None;
        }
        let game_key = self.id.key();
        let runner = self.id.runner.clone();
        let current_override = models(cx)
            .settings
            .read(cx)
            .app
            .game_accounts
            .get(&game_key)
            .cloned();
        let label = if acc.display_name.trim().is_empty() {
            acc.account_id.clone()
        } else {
            acc.display_name.clone()
        };
        let btn = Button::new(id)
            .debug_selector(move || id.into())
            .outline()
            .rounded(px(999.))
            .when(compact, |b| b.xsmall().icon(IconName::ChevronDown))
            .when(!compact, |b| b.small().icon(IconName::CircleUser))
            .label(label)
            .tooltip(t("game.info.account"))
            .dropdown_menu(move |menu, _, _| {
                let (key_auto, value) = (game_key.clone(), runner.clone());
                let mut menu = menu
                    .item(
                        PopupMenuItem::new(t("game.info.account_auto"))
                            .checked(current_override.is_none())
                            .on_click(move |_, _, cx| {
                                let (b, key) = (backend(cx), key_auto.clone());
                                b.settings.update_app(move |s| {
                                    s.game_accounts.remove(&key);
                                });
                                b.bus.emit(Event::LibraryChanged(value.clone()));
                            }),
                    )
                    .separator();
                for choice in &choices {
                    let display = if choice.display_name.trim().is_empty() {
                        choice.account_id.clone()
                    } else {
                        choice.display_name.clone()
                    };
                    let checked = current_override.as_deref() == Some(choice.account_id.as_str());
                    let (key_set, account_id, value) =
                        (game_key.clone(), choice.account_id.clone(), runner.clone());
                    menu = menu.item(PopupMenuItem::new(display).checked(checked).on_click(
                        move |_, _, cx| {
                            let (b, key, id) = (backend(cx), key_set.clone(), account_id.clone());
                            b.settings.update_app(move |s| {
                                s.game_accounts.insert(key, id);
                            });
                            b.bus.emit(Event::LibraryChanged(value.clone()));
                        },
                    ));
                }
                menu
            });
        Some(btn.into_any_element())
    }

    /// Account row value: plain text when only one account applies, or a
    /// compact capsule dropdown when multiple signed-in accounts can run/install the game.
    pub(super) fn render_account_value(
        &self,
        game: &GameInfo,
        store: &irori_settings_schema::DynStore,
        acc: &irori_core::UserInfo,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.build_account_switcher_button(game, store, acc, "game-account-picker", true, cx)
            .unwrap_or_else(|| text(acc.display_name.clone()))
    }
}
