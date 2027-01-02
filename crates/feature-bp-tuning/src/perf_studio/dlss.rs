//! Big Picture Performance Studio DLSS / NGX row helpers, 10-foot picker
//! options, DX12 Agility SDK proxy conflict warning, and anti-cheat
//! confirmation gating.

use gpui_kit::{Context, SharedString};
use irori_core::cmd_spec::CancellationToken;
use irori_services_media_tuning::{DlssGameStatus, DlssSlotSelection, MediaTuningServiceExt as _};
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::hooks::PickerOption;
use irori_ui_bigpicture::types::{DlssPickerAction, PerfScope, PickerKind, RowControl};

use super::actions::PerfSnapshot;
use super::{PerfStudioState, active_opti_fsr4, apply_opti_fsr4};
use crate::BpTuningView;

/// Whether the compact `DLSS / NGX` row should appear in Big Picture for `st`:
/// visible in game scope only when the user has imported at least one local
/// DLSS/NGX DLL or the game already has a DLSS manifest on disk.
pub(crate) fn dlss_row_visible(st: &PerfStudioState) -> bool {
    if !matches!(st.scope, PerfScope::Game(_, _)) {
        return false;
    }
    st.dlss_status
        .as_ref()
        .is_some_and(|s| !s.library.entries.is_empty() || s.manifest.is_some())
}

/// Whether `proxy_dll` conflicts with a detected DX12 Agility SDK installation.
pub(crate) fn agility_d3d12_warning(agility_detected: bool, proxy_dll: &str) -> bool {
    agility_detected && proxy_dll.trim().eq_ignore_ascii_case("d3d12.dll")
}

/// Whether `action` writes/enables a custom DLL in the game folder and therefore
/// requires explicit anti-cheat confirmation when the game uses anti-cheat.
pub(crate) fn action_requires_anticheat_confirm(action: &DlssPickerAction) -> bool {
    matches!(
        action,
        DlssPickerAction::ToggleEnabled(true)
            | DlssPickerAction::ApplySlot {
                library_id: Some(_),
                ..
            }
    )
}

/// Build the 2-option anti-cheat confirmation picker list with Cancel focused
/// first (`ix = 0`) and danger-tinted Confirm at `ix = 1`.
pub(crate) fn dlss_anticheat_confirm_options(c: Colors) -> Vec<PickerOption> {
    vec![
        PickerOption {
            label: t("bigpicture.overlay.cancel"),
            subtitle: None,
            badge: None,
            dot: Some(c.muted_foreground),
            selected: false,
            locked: false,
        },
        PickerOption {
            label: t("bigpicture.perf.dlss_anticheat_confirm"),
            subtitle: None,
            badge: None,
            dot: Some(c.danger),
            selected: false,
            locked: false,
        },
    ]
}

fn dlss_action_pairs(status: &DlssGameStatus, c: Colors) -> Vec<(PickerOption, DlssPickerAction)> {
    let mut out = Vec::new();
    if let Some(m) = status.manifest.as_ref().filter(|m| !m.files.is_empty()) {
        let (label, color) = if m.enabled {
            (t("bigpicture.perf.dlss_disable"), c.muted_foreground)
        } else {
            (t("bigpicture.perf.dlss_enable"), c.green)
        };
        out.push((
            PickerOption {
                label,
                subtitle: None,
                badge: None,
                dot: Some(color),
                selected: false,
                locked: false,
            },
            DlssPickerAction::ToggleEnabled(!m.enabled),
        ));
    }

    for slot in &status.slots {
        for entry in status
            .library
            .entries
            .iter()
            .filter(|e| e.kind == slot.kind)
        {
            let selected = slot.active_library_id.as_deref() == Some(entry.id.as_str());
            let ver = entry
                .version
                .as_deref()
                .unwrap_or(entry.id.get(..8).unwrap_or("local"));
            out.push((
                PickerOption {
                    label: format!("{} · {}", slot.file_name, ver).into(),
                    subtitle: slot
                        .original_version
                        .as_deref()
                        .map(|v| t_args("bigpicture.perf.dlss_orig_sub", &[("ver", v)])),
                    badge: None,
                    dot: Some(if selected { c.green } else { c.primary }),
                    selected,
                    locked: false,
                },
                DlssPickerAction::ApplySlot {
                    rel_path: slot.rel_path.clone(),
                    library_id: Some(entry.id.clone()),
                },
            ));
        }
    }

    if status
        .manifest
        .as_ref()
        .is_some_and(|m| !m.files.is_empty())
    {
        out.push((
            PickerOption {
                label: t("bigpicture.perf.dlss_restore"),
                subtitle: None,
                badge: None,
                dot: Some(c.danger),
                selected: false,
                locked: false,
            },
            DlssPickerAction::RestoreOriginal,
        ));
    }
    out
}

impl BpTuningView {
    pub(crate) fn opti_fsr4_row_meta(&self, snap: &PerfSnapshot) -> (SharedString, RowControl) {
        let mode = active_opti_fsr4(
            snap.fsr4_upgrade,
            snap.fsr4_rdna3_upgrade,
            snap.optiscaler.force_fsr4_i8,
            snap.optiscaler.fsr4_gpu_mode,
        );
        let label = mode
            .brand_name()
            .map(SharedString::new_static)
            .unwrap_or_else(|| t("bigpicture.toggle.off"));
        ("FSR 4".into(), RowControl::Stepper { label, fill: None })
    }

    pub(crate) fn apply_opti_fsr4_row(&mut self, step: isize, cx: &mut Context<Self>) {
        self.mutate_optiscaler_game(
            move |g| {
                let next = active_opti_fsr4(
                    g.fsr4_upgrade,
                    g.fsr4_rdna3_upgrade,
                    g.optiscaler.force_fsr4_i8,
                    g.optiscaler.fsr4_gpu_mode,
                )
                .step(step);
                let (r4, r23, i8, mode) = apply_opti_fsr4(next);
                g.fsr4_upgrade = r4;
                g.fsr4_rdna3_upgrade = r23;
                g.optiscaler.force_fsr4_i8 = i8;
                g.optiscaler.fsr4_gpu_mode = mode;
            },
            cx,
        );
    }

    pub(crate) fn format_str_choice_label(
        &self,
        row: &irori_ui_bigpicture::types::PerfRow,
        formatted: SharedString,
        snap: &PerfSnapshot,
    ) -> SharedString {
        if *row == irori_ui_bigpicture::types::PerfRow::OptiProxyDll
            && self.perf_studio.as_ref().is_some_and(|s| {
                agility_d3d12_warning(s.optiscaler_agility_sdk, &snap.optiscaler.proxy_dll)
            })
        {
            return t_args(
                "bigpicture.perf.opti_agility_warn_value",
                &[("dll", formatted.as_ref())],
            );
        }
        formatted
    }

    pub(crate) fn dlss_swap_row_meta(&self) -> (SharedString, RowControl) {
        let dlss = self
            .perf_studio
            .as_ref()
            .and_then(|s| s.dlss_status.as_ref());
        let (label, installed) = match dlss.and_then(|s| s.manifest.as_ref()) {
            Some(m) if !m.files.is_empty() && m.enabled => {
                let n = m.files.len().to_string();
                let txt = if m.files.len() == 1 {
                    t("bigpicture.perf.dlss_custom_one")
                } else {
                    t_args(
                        "bigpicture.perf.dlss_custom_other",
                        &[("count", n.as_str())],
                    )
                };
                (txt, true)
            }
            Some(m) if !m.files.is_empty() => (t("bigpicture.toggle.off"), false),
            _ => (t("bigpicture.perf.dlss_original"), false),
        };
        ("DLSS / NGX".into(), RowControl::Action { label, installed })
    }

    pub(crate) fn dlss_picker_options(&self, c: Colors) -> Vec<PickerOption> {
        self.perf_studio
            .as_ref()
            .and_then(|s| s.dlss_status.as_ref())
            .map(|status| {
                dlss_action_pairs(status, c)
                    .into_iter()
                    .map(|(opt, _)| opt)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn handle_dlss_picker_choice(&mut self, ix: usize, cx: &mut Context<Self>) {
        let picked = self.perf_studio.as_ref().and_then(|st| {
            let status = st.dlss_status.as_ref()?;
            let c = Colors::base(cx);
            let pairs = dlss_action_pairs(status, c);
            let (_, action) = pairs.into_iter().nth(ix)?;
            let anticheat = st.optiscaler_anticheat.clone();
            let game_title = match &st.scope {
                PerfScope::Game(_, title) => title.clone(),
                PerfScope::Global => String::new(),
            };
            Some((action, anticheat, game_title))
        });
        self.close_picker(cx);
        let Some((action, anticheat, game_title)) = picked else {
            return;
        };
        if action_requires_anticheat_confirm(&action) && !anticheat.is_empty() {
            self.open_picker(
                PickerKind::DlssAntiCheatConfirm {
                    game_title,
                    anticheat: anticheat.join(", "),
                    action,
                },
                cx,
            );
        } else {
            self.execute_dlss_picker_action(action, cx);
        }
    }

    pub(crate) fn execute_dlss_picker_action(
        &mut self,
        action: DlssPickerAction,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self
            .perf_studio
            .as_ref()
            .filter(|st| st.busy_label.is_none() && !st.dlss_busy)
        else {
            return;
        };
        let Some(id) = st.scope.game_id().cloned() else {
            return;
        };
        let current_slots = st
            .dlss_status
            .as_ref()
            .map(|s| s.slots.clone())
            .unwrap_or_default();
        let b = irori_ui::backend(cx);
        let b_work = b.clone();
        let id_work = id.clone();
        let task = b.spawn(async move {
            let res: anyhow::Result<SharedString> = async {
                match action {
                    DlssPickerAction::ToggleEnabled(on) => {
                        b_work.set_dlss_enabled(&id_work, on).await?;
                        Ok(t(if on {
                            "bigpicture.perf.dlss_enabled_msg"
                        } else {
                            "bigpicture.perf.dlss_disabled_msg"
                        }))
                    }
                    DlssPickerAction::ApplySlot {
                        rel_path,
                        library_id,
                    } => {
                        let mut selections: Vec<DlssSlotSelection> = current_slots
                            .into_iter()
                            .filter_map(|s| {
                                if s.rel_path == rel_path {
                                    None
                                } else {
                                    s.active_library_id.map(|lib| DlssSlotSelection {
                                        rel_path: s.rel_path,
                                        library_id: lib,
                                    })
                                }
                            })
                            .collect();
                        if let Some(lib) = library_id {
                            selections.push(DlssSlotSelection {
                                rel_path,
                                library_id: lib,
                            });
                        }
                        b_work
                            .apply_dlss_swap(&id_work, selections, CancellationToken::new())
                            .await?;
                        Ok(t("bigpicture.perf.dlss_applied_msg"))
                    }
                    DlssPickerAction::RestoreOriginal => {
                        b_work.remove_dlss(&id_work).await?;
                        Ok(t("bigpicture.perf.dlss_restored_msg"))
                    }
                }
            }
            .await;
            let refreshed = b_work.dlss_game_status(&id_work).await.ok();
            (res, refreshed)
        });
        if let Some(st) = self.perf_studio.as_mut() {
            st.dlss_busy = true;
            st._install_task = Some(cx.spawn(async move |this, cx| {
                let Ok((res, refreshed)) = task.await else {
                    return;
                };
                if this
                    .update(cx, |this, cx| {
                        if let Some(st) = this.perf_studio.as_mut()
                            && st.scope.game_id() == Some(&id)
                        {
                            st.dlss_busy = false;
                            if let Some(status) = refreshed {
                                st.dlss_status = Some(status);
                            }
                            match res {
                                Ok(msg) => st.set_toast(msg, false),
                                Err(err) => {
                                    st.set_toast(SharedString::from(format!("{err:#}")), true)
                                }
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    tracing::debug!("BP tuning view dropped during DLSS update");
                }
            }));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use irori_core::{GameId, Runner};
    use irori_services_media_tuning::{
        DlssLibraryEntry, DlssLibraryIndex, GameNgxSlot, NgxDllKind,
    };

    fn sample_state(scope: PerfScope) -> PerfStudioState {
        PerfStudioState::new(
            irori_ui_bigpicture::types::PerfTab::Upscaling,
            scope,
            None,
            None,
        )
    }

    #[test]
    fn dlss_row_gating_agility_warning_and_anticheat_confirm_defaults() {
        let global = sample_state(PerfScope::Global);
        assert!(!dlss_row_visible(&global));

        let mut game = sample_state(PerfScope::Game(
            GameId::new(Runner::Steam, "100"),
            "Game".into(),
        ));
        assert!(!dlss_row_visible(&game));

        let entry = DlssLibraryEntry {
            id: "a".repeat(64),
            kind: NgxDllKind::Dlss,
            file_name: "nvngx_dlss.dll".into(),
            version: Some("5.0.0.0".into()),
            size: 1024,
            imported_at_unix: 0,
            source_label: "Local".into(),
        };
        game.dlss_status = Some(DlssGameStatus {
            library: DlssLibraryIndex {
                version: 1,
                entries: vec![entry.clone()],
            },
            slots: vec![GameNgxSlot {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                kind: NgxDllKind::Dlss,
                file_name: "nvngx_dlss.dll".into(),
                original_version: Some("3.5.0.0".into()),
                original_sha256: Some("b".repeat(64)),
                active_library_id: None,
                added_only: false,
                enabled: false,
            }],
            ..Default::default()
        });
        assert!(dlss_row_visible(&game));

        assert!(agility_d3d12_warning(true, "d3d12.dll"));
        assert!(!agility_d3d12_warning(true, "dxgi.dll"));
        assert!(!agility_d3d12_warning(false, "d3d12.dll"));

        assert!(action_requires_anticheat_confirm(
            &DlssPickerAction::ApplySlot {
                rel_path: PathBuf::from("nvngx_dlss.dll"),
                library_id: Some(entry.id),
            }
        ));
        assert!(action_requires_anticheat_confirm(
            &DlssPickerAction::ToggleEnabled(true)
        ));
        assert!(!action_requires_anticheat_confirm(
            &DlssPickerAction::RestoreOriginal
        ));
        assert!(!action_requires_anticheat_confirm(
            &DlssPickerAction::ToggleEnabled(false)
        ));
    }
}
