//! Horizontal `CapsuleTabs` switcher for `Settings -> Saves & backup`
//! (`Game saves` | `Library backup` | `Sync`).

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, Styled as _, div};
use irori_services_backups::BackupsServiceExt as _;
use irori_settings_schema::SyncMode;
use irori_ui::backend;
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::i18n::t;

use super::{BackupPanel, BackupTab};

const TAB_ORDER: [BackupTab; 3] = [BackupTab::Saves, BackupTab::Library, BackupTab::Sync];
const TAB_SELECTORS: [&str; 3] = ["backup-tab-saves", "backup-tab-library", "backup-tab-sync"];

fn status_dot(
    tab_id: &'static str,
    alert: Option<Hsla>,
    changed: bool,
    warning: Hsla,
) -> Option<AnyElement> {
    if let Some(color) = alert {
        return Some(
            div()
                .debug_selector(move || format!("backup-tab-alert-{tab_id}"))
                .flex_none()
                .size_1p5()
                .rounded_full()
                .bg(color)
                .into_any_element(),
        );
    }
    changed.then(|| {
        div()
            .debug_selector(move || format!("subtab-changed-dot-{tab_id}"))
            .flex_none()
            .size_1p5()
            .rounded_full()
            .bg(warning)
            .into_any_element()
    })
}

impl BackupPanel {
    /// Horizontal `CapsuleTabs` bar with alert dots only for actionable issues
    /// and standard changed-setting dots when highlight mode is enabled.
    pub(super) fn render_tab_cards(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (warning, danger) = (theme.warning, theme.danger);
        let b = backend(cx);
        let app = b.settings.app();

        let saves_alert = matches!(self.ludusavi.info(cx), Some(None)).then_some(warning);
        let library_alert = b.backup_status().last_error.is_some().then_some(danger);
        let sync_summary = self.sync.read(cx).summary(cx);
        let sync_alert = if sync_summary.mode == SyncMode::Off {
            None
        } else if sync_summary.has_error {
            Some(danger)
        } else if sync_summary.conflicts > 0 {
            Some(warning)
        } else {
            None
        };

        let highlight_on = app.ui.highlight_changed_settings;
        let saves_changed =
            highlight_on && crate::changed_defaults::backup_saves_changed_count(&app) > 0;
        let library_changed =
            highlight_on && crate::changed_defaults::backup_library_changed_count(&app) > 0;

        let [saves_spec, library_spec, sync_spec] = crate::layout::BACKUP_TABS else {
            unreachable!("BACKUP_TABS defines saves, library, and sync");
        };
        let specs = [
            (saves_spec, saves_alert, saves_changed),
            (library_spec, library_alert, library_changed),
            (sync_spec, sync_alert, false),
        ];
        let selected = TAB_ORDER.iter().position(|&t| t == self.tab).unwrap_or(0);

        CapsuleTabs::new("settings-backup-tabs")
            .selected_index(selected)
            .children(specs.into_iter().zip(TAB_SELECTORS).map(
                |((spec, alert, changed), selector)| {
                    CapsuleTab::new(t(spec.label_key))
                        .icon(spec.icon)
                        .debug_selector(selector)
                        .opt_suffix(status_dot(spec.id, alert, changed, warning))
                },
            ))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                if let Some(&tab) = TAB_ORDER.get(*ix) {
                    this.set_tab(tab, cx);
                }
            }))
    }
}
