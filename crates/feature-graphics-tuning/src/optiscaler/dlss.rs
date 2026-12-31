//! Progressive-disclosure `DLSS / NGX DLLs` section inside [`OptiscalerPanel`].
//! Always reachable (whether OptiScaler is installed or not) so users can
//! import local `nvngx_*.dll` files, scan installed games for existing DLSS
//! DLLs, and swap, toggle, or restore per game in 1 click.

use std::collections::HashSet;

use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
use irori_reshade::{DlssLibraryEntry, GameNgxSlot, NgxDllKind};
use irori_services_media_tuning::{DlssGameStatus, ScannedGameDll};
use irori_ui::components::SettingRow;
use irori_ui::style::KeyboardFocusable as _;

use super::controls::header;
use super::*;
use crate::graphics_mods::{anticheat_pill, dyn_btn, tonal_strip};

fn dlss_version_label(entry: &DlssLibraryEntry) -> SharedString {
    match entry.version.as_deref() {
        Some(v) if !v.is_empty() => SharedString::from(v.to_string()),
        _ => {
            let short = entry.id.get(..8).unwrap_or(&entry.id);
            SharedString::from(format!("local-{short}"))
        }
    }
}

fn dlss_summary_pill(status: Option<&DlssGameStatus>) -> Option<AnyElement> {
    let status = status?;
    if let Some(m) = &status.manifest {
        let count = m.files.len();
        if count > 0 {
            if !m.enabled {
                return Some(Pill::neutral(t("settings.dlss.status.disabled")).into_any_element());
            }
            let count_str = count.to_string();
            let label = if count == 1 {
                t("settings.dlss.status.custom_one")
            } else {
                t_args(
                    "settings.dlss.status.custom_other",
                    &[("count", count_str.as_str())],
                )
            };
            return Some(Pill::tonal(label, PillTone::Success).into_any_element());
        }
    }
    if !status.slots.is_empty() {
        let count_str = status.slots.len().to_string();
        let label = if status.slots.len() == 1 {
            t("settings.dlss.status.detected_one")
        } else {
            t_args(
                "settings.dlss.status.detected_other",
                &[("count", count_str.as_str())],
            )
        };
        return Some(Pill::neutral(label).into_any_element());
    }
    None
}

impl OptiscalerPanel {
    pub(super) fn render_dlss_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let status = self.dlss_status.as_ref();
        let open = self.dlss_open;

        let mut head = header(IconName::Cpu, t("settings.dlss.title"), c.info, cx)
            .id("optiscaler-dlss-disclosure")
            .debug_selector(|| "optiscaler-dlss-disclosure".to_owned())
            .cursor_pointer()
            .keyboard_focusable(cx)
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(|p, _, w, cx| p.toggle_dlss_section(w, cx)));

        if let Some(pill) = dlss_summary_pill(status) {
            head = head.child(pill);
        }
        if let Some(ac) = status.and_then(|s| anticheat_pill(&s.anticheat)) {
            head = head.child(ac);
        }
        head = head.child(
            Icon::new(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .small()
            .text_color(c.muted),
        );

        let body = open.then(|| self.render_dlss_body(cx));
        SectionCard::new()
            .row(head.into_any_element())
            .opt_row(body)
            .into_any_element()
    }

    fn render_dlss_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some() || self.dlss_busy;
        if self.dlss_loading && self.dlss_status.is_none() {
            return div()
                .px_4()
                .py_3()
                .child(muted(t("settings.dlss.loading"), cx))
                .into_any_element();
        }
        let Some(dlss) = self.dlss_status.as_ref() else {
            return div()
                .px_4()
                .py_3()
                .child(muted(t("settings.dlss.help"), cx))
                .into_any_element();
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(self.render_dlss_toolbar(dlss, busy, cx));
        if !self.dlss_scanned.is_empty() {
            rows.push(self.render_dlss_scanned_strip(busy, cx));
        }

        if dlss.slots.is_empty() {
            rows.push(
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .child(muted(t("settings.dlss.no_game_dlls"), cx))
                    .into_any_element(),
            );
        } else {
            for (idx, slot) in dlss.slots.iter().enumerate() {
                rows.push(self.render_dlss_slot_row(idx, slot, dlss, busy, cx));
            }
        }

        // Offer 1-click "Add <file> to game" for any imported NGX kind not yet
        // present in the game (such as nvngx_dlssnr.dll for DLSS 5).
        let present_kinds: HashSet<&NgxDllKind> = dlss.slots.iter().map(|s| &s.kind).collect();
        let mut offered_kinds: HashSet<&NgxDllKind> = HashSet::new();
        for (idx, entry) in dlss.library.entries.iter().enumerate() {
            if present_kinds.contains(&entry.kind) || !offered_kinds.insert(&entry.kind) {
                continue;
            }
            rows.push(self.render_dlss_add_row(idx, entry, dlss, busy, cx));
        }

        divided_stack(rows, cx)
    }

    fn render_dlss_toolbar(
        &self,
        dlss: &DlssGameStatus,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mut import_btn = CapsuleBtn::outline("dlss-import-file", t("settings.dlss.import_dll"));
        import_btn.size = gpui_kit::component::Size::XSmall;
        import_btn.icon = Some(IconName::FolderOpen);
        import_btn.disabled = busy;
        import_btn.on_click = Some(Box::new(
            cx.listener(|this, _, w, cx| this.import_dlss_file(w, cx)),
        ));

        let scan_btn = if self.dlss_scanning {
            let mut cancel = CapsuleBtn::outline("dlss-scan-cancel", t("settings.common.cancel"));
            cancel.size = gpui_kit::component::Size::XSmall;
            cancel.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
                this.cancel_dlss_scan(cx);
            })));
            cancel
        } else {
            let mut scan = CapsuleBtn::ghost("dlss-scan-games", t("settings.dlss.scan_games"));
            scan.size = gpui_kit::component::Size::XSmall;
            scan.icon = Some(IconName::Search);
            scan.disabled = busy;
            scan.on_click = Some(Box::new(
                cx.listener(|this, _, w, cx| this.scan_games_for_dlss(w, cx)),
            ));
            scan
        };

        let mut controls = h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(import_btn)
            .child(scan_btn);

        if let Some(m) = dlss.manifest.as_ref().filter(|m| !m.files.is_empty()) {
            let mut restore =
                CapsuleBtn::ghost("dlss-restore-original", t("settings.dlss.restore_original"));
            restore.size = gpui_kit::component::Size::XSmall;
            restore.icon = Some(IconName::RotateCcw);
            restore.disabled = busy;
            restore.on_click = Some(Box::new(
                cx.listener(|this, _, w, cx| this.confirm_remove_dlss(w, cx)),
            ));
            let toggle = Switch::new("dlss-enabled")
                .checked(m.enabled)
                .disabled(busy)
                .accessibility_label(t("settings.dlss.enabled"))
                .on_change(cx.listener(|this, on: &bool, w, cx| {
                    this.toggle_dlss_enabled(*on, w, cx);
                }));
            controls = controls.child(restore).child(toggle);
        }

        tonal_strip(cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("settings.dlss.help")),
            )
            .child(controls)
            .into_any_element()
    }

    fn render_dlss_scanned_strip(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let unimported = self
            .dlss_scanned
            .iter()
            .filter(|s| !s.already_in_library)
            .count();
        let count_str = self.dlss_scanned.len().to_string();
        let title = if self.dlss_scanned.len() == 1 {
            t("settings.dlss.scan_found_one")
        } else {
            t_args(
                "settings.dlss.scan_found_other",
                &[("count", count_str.as_str())],
            )
        };
        let mut hdr_actions = h_flex().items_center().gap_1p5();
        if unimported > 1 {
            let mut add_all =
                CapsuleBtn::outline("dlss-scan-import-all", t("settings.dlss.import_all"));
            add_all.size = gpui_kit::component::Size::XSmall;
            add_all.disabled = busy;
            add_all.on_click =
                Some(Box::new(cx.listener(|this, _, w, cx| {
                    this.import_all_scanned_dlls(w, cx)
                })));
            hdr_actions = hdr_actions.child(add_all);
        }
        let mut dismiss = CapsuleBtn::icon_only(
            "dlss-scan-dismiss",
            IconName::Close,
            t("settings.common.cancel"),
        );
        dismiss.size = gpui_kit::component::Size::XSmall;
        dismiss.on_click = Some(Box::new(cx.listener(|this, _, _, cx| {
            this.dlss_scanned.clear();
            cx.notify();
        })));
        hdr_actions = hdr_actions.child(dismiss);

        let mut list = v_flex().w_full().gap_1().px_4().py_2().child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_xs().font_medium().text_color(c.fg).child(title))
                .child(hdr_actions),
        );
        for (idx, item) in self.dlss_scanned.iter().take(12).enumerate() {
            list = list.child(self.render_scanned_item(idx, item, busy, cx));
        }
        list.into_any_element()
    }

    fn render_scanned_item(
        &self,
        idx: usize,
        item: &ScannedGameDll,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let ver = item
            .version
            .as_deref()
            .unwrap_or(item.sha256.get(..8).unwrap_or("local"));
        let summary = format!("{} · {} ({})", item.game_title, item.file_name, ver);
        let action: AnyElement = if item.already_in_library {
            Pill::neutral(t("settings.dlss.imported_badge")).into_any_element()
        } else {
            let path = item.path.clone();
            let source = item.game_title.clone();
            let mut btn = dyn_btn(
                format!("dlss-scan-add-{idx}"),
                irori_ui::components::CapsuleBtnVariant::Outline,
                t("settings.dlss.add_to_library"),
            );
            btn.size = gpui_kit::component::Size::XSmall;
            btn.disabled = busy;
            btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.import_scanned_dll(path.clone(), source.clone(), w, cx);
            })));
            btn.into_any_element()
        };
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(c.muted)
                    .child(summary),
            )
            .child(action)
            .into_any_element()
    }

    fn render_dlss_slot_row(
        &self,
        idx: usize,
        slot: &GameNgxSlot,
        dlss: &DlssGameStatus,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let matching: Vec<&DlssLibraryEntry> = dlss
            .library
            .entries
            .iter()
            .filter(|e| e.kind == slot.kind)
            .collect();
        let rel_dir = slot
            .rel_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.display().to_string());
        let orig_label = match (&slot.original_version, &rel_dir) {
            (Some(v), Some(d)) => t_args("settings.dlss.slot_orig_dir", &[("ver", v), ("dir", d)]),
            (Some(v), None) => t_args("settings.dlss.slot_orig", &[("ver", v)]),
            (None, Some(d)) => SharedString::from(d.clone()),
            (None, None) => t("settings.dlss.slot_added"),
        };

        let mut options = h_flex().flex_wrap().items_center().gap_1();
        if !slot.added_only {
            let is_orig = slot.active_library_id.is_none();
            let rel = slot.rel_path.clone();
            let mut orig_btn = dyn_btn(
                format!("dlss-slot-{idx}-orig"),
                if is_orig {
                    irori_ui::components::CapsuleBtnVariant::Primary
                } else {
                    irori_ui::components::CapsuleBtnVariant::Outline
                },
                t("settings.dlss.original"),
            );
            orig_btn.size = gpui_kit::component::Size::XSmall;
            orig_btn.disabled = busy || is_orig;
            orig_btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                this.request_dlss_slot_change(rel.clone(), None, w, cx);
            })));
            options = options.child(orig_btn);
        }

        if matching.is_empty() {
            options = options.child(Pill::neutral(t("settings.dlss.no_library_match")));
        } else {
            for (e_idx, entry) in matching.iter().enumerate() {
                let selected = slot.active_library_id.as_deref() == Some(entry.id.as_str());
                let rel = slot.rel_path.clone();
                let lib_id = entry.id.clone();
                let mut btn = dyn_btn(
                    format!("dlss-slot-{idx}-lib-{e_idx}"),
                    if selected {
                        irori_ui::components::CapsuleBtnVariant::Primary
                    } else {
                        irori_ui::components::CapsuleBtnVariant::Outline
                    },
                    dlss_version_label(entry),
                );
                btn.size = gpui_kit::component::Size::XSmall;
                btn.disabled = busy || selected;
                btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
                    this.request_dlss_slot_change(rel.clone(), Some(lib_id.clone()), w, cx);
                })));
                options = options.child(btn);
            }
        }

        let mut setting = SettingRow::new(
            SharedString::from(slot.file_name.clone()),
            options.into_any_element(),
        )
        .help(orig_label);
        if slot.active_library_id.is_some() {
            setting.status = Some(if slot.enabled {
                Pill::tonal(t("settings.optiscaler.status.active"), PillTone::Success)
                    .into_any_element()
            } else {
                Pill::neutral(t("settings.dlss.status.disabled")).into_any_element()
            });
        }
        div().py_1().child(setting).into_any_element()
    }

    fn render_dlss_add_row(
        &self,
        idx: usize,
        entry: &DlssLibraryEntry,
        dlss: &DlssGameStatus,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target_rel = if dlss.default_add_dir_rel.as_os_str().is_empty() {
            PathBuf::from(&entry.file_name)
        } else {
            dlss.default_add_dir_rel.join(&entry.file_name)
        };
        let lib_id = entry.id.clone();
        let ver = dlss_version_label(entry);
        let mut add_btn = dyn_btn(
            format!("dlss-add-new-{idx}"),
            irori_ui::components::CapsuleBtnVariant::Outline,
            t_args("settings.dlss.add_version", &[("ver", ver.as_ref())]),
        );
        add_btn.size = gpui_kit::component::Size::XSmall;
        add_btn.icon = Some(IconName::Plus);
        add_btn.disabled = busy;
        add_btn.on_click = Some(Box::new(cx.listener(move |this, _, w, cx| {
            this.request_dlss_slot_change(target_rel.clone(), Some(lib_id.clone()), w, cx);
        })));
        let label = t_args("settings.dlss.add_to_game", &[("file", &entry.file_name)]);
        let setting = SettingRow::new(label, add_btn.into_any_element())
            .help(t("settings.dlss.add_to_game_help"));
        div().py_1().child(setting).into_any_element()
    }
}
