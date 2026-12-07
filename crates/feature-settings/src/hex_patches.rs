//! Per-game `Hex patches` panel: 1-click aspect-ratio/ultrawide fixes,
//! guided custom Find & Replace / At Offset patching, anti-cheat confirmation,
//! and SHA-256 verified 1-click restore / post-update re-apply.

mod actions;
mod render;
mod render_custom;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, PathPromptOptions, SharedString, Subscription, Window,
};
use irori_core::GameId;
use irori_services::displays::DisplayReport;
use irori_services::hex_patch::{
    AspectBase, HexBackupState, HexCandidateBinary, HexFileStatus, HexGameStatus, HexMatch,
    HexScanResult, parse_hex_pattern, parse_offset,
};
use irori_ui::backend;
use irori_ui::i18n::t;

use crate::i18n::LanguageStamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetPreset {
    AutoMonitor,
    Ratio16x10,
    Ratio21x9Fhd,
    Ratio21x9Qhd,
    Ratio32x9,
    Custom,
}

impl TargetPreset {
    pub(super) const ALL: &'static [TargetPreset] = &[
        TargetPreset::AutoMonitor,
        TargetPreset::Ratio16x10,
        TargetPreset::Ratio21x9Fhd,
        TargetPreset::Ratio21x9Qhd,
        TargetPreset::Ratio32x9,
        TargetPreset::Custom,
    ];

    pub(super) fn slug(self) -> &'static str {
        match self {
            TargetPreset::AutoMonitor => "monitor",
            TargetPreset::Ratio16x10 => "16x10",
            TargetPreset::Ratio21x9Fhd => "21x9-fhd",
            TargetPreset::Ratio21x9Qhd => "21x9-qhd",
            TargetPreset::Ratio32x9 => "32x9",
            TargetPreset::Custom => "custom",
        }
    }

    pub(super) fn fixed_dimensions(self) -> Option<(u32, u32)> {
        match self {
            TargetPreset::Ratio16x10 => Some((1280, 800)),
            TargetPreset::Ratio21x9Fhd => Some((2560, 1080)),
            TargetPreset::Ratio21x9Qhd => Some((3440, 1440)),
            TargetPreset::Ratio32x9 => Some((5120, 1440)),
            TargetPreset::AutoMonitor | TargetPreset::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CustomMode {
    FindReplace,
    AtOffset,
}

#[derive(Clone)]
pub(super) struct BinaryItem {
    pub path: PathBuf,
    pub label: SharedString,
}

impl SelectItem for BinaryItem {
    type Value = PathBuf;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.path
    }
}

pub(super) enum LoadState {
    Idle,
    Loading,
    Ready(Box<HexGameStatus>),
    Failed(SharedString),
}

pub(super) enum ScanState {
    Idle,
    Scanning,
    Ready(HexScanResult),
    Failed(SharedString),
}

pub(super) enum OffsetPreviewState {
    Idle,
    Loading,
    Ready(HexMatch),
    Failed(SharedString),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BusyOp {
    Applying,
    Restoring,
    Reapplying,
}

pub struct HexPatchesPanel {
    pub(super) id: GameId,
    pub(super) load: LoadState,
    pub(super) displays: Option<Arc<DisplayReport>>,
    pub(super) selected_target: Option<PathBuf>,
    pub(super) binary_select: Entity<SelectState<Vec<BinaryItem>>>,

    // 1-Click Ultrawide / Aspect Ratio hero state
    pub(super) aspect_preset: TargetPreset,
    pub(super) aspect_base: AspectBase,
    pub(super) custom_w: Entity<InputState>,
    pub(super) custom_h: Entity<InputState>,
    pub(super) preset_scan: ScanState,
    preset_scan_gen: u64,

    // Custom Hex Patch state
    pub(super) custom_mode: CustomMode,
    pub(super) find_input: Entity<InputState>,
    pub(super) replace_input: Entity<InputState>,
    pub(super) offset_input: Entity<InputState>,
    pub(super) label_input: Entity<InputState>,
    pub(super) custom_scan: ScanState,
    pub(super) selected_offsets: HashSet<u64>,
    custom_scan_gen: u64,
    pub(super) offset_preview: OffsetPreviewState,
    offset_preview_gen: u64,

    pub(super) busy: Option<BusyOp>,
    pub(super) language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl HexPatchesPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let binary_select =
            cx.new(|cx| SelectState::new(Vec::<BinaryItem>::new(), None, window, cx));
        let custom_w = cx.new(|cx| InputState::new(window, cx).placeholder("3440"));
        let custom_h = cx.new(|cx| InputState::new(window, cx).placeholder("1440"));
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("39 8E E3 3F"));
        let replace_input = cx.new(|cx| InputState::new(window, cx).placeholder("8E E3 18 40"));
        let offset_input = cx.new(|cx| InputState::new(window, cx).placeholder("0x0024B810"));
        let label_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.hex.custom.name_placeholder"))
        });

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &binary_select,
            window,
            |this, _, event: &SelectEvent<Vec<BinaryItem>>, window, cx| {
                if let SelectEvent::Confirm(Some(path)) = event {
                    this.select_target(path.clone(), window, cx);
                }
            },
        ));
        for input in [&custom_w, &custom_h] {
            subs.push(
                cx.subscribe_in(input, window, |_this, _, ev: &InputEvent, _, cx| {
                    if matches!(
                        ev,
                        InputEvent::Change | InputEvent::Blur | InputEvent::PressEnter { .. }
                    ) {
                        cx.notify();
                    }
                }),
            );
        }
        subs.push(cx.subscribe_in(
            &find_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.custom_scan = ScanState::Idle;
                    this.selected_offsets.clear();
                    cx.notify();
                } else if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.scan_custom(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &replace_input,
            window,
            |_this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &offset_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.offset_preview = OffsetPreviewState::Idle;
                    cx.notify();
                } else if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.preview_offset(window, cx);
                }
            },
        ));

        Self {
            id,
            load: LoadState::Idle,
            displays: None,
            selected_target: None,
            binary_select,
            aspect_preset: TargetPreset::Ratio21x9Qhd,
            aspect_base: AspectBase::Ratio16x9Float,
            custom_w,
            custom_h,
            preset_scan: ScanState::Idle,
            preset_scan_gen: 0,
            custom_mode: CustomMode::FindReplace,
            find_input,
            replace_input,
            offset_input,
            label_input,
            custom_scan: ScanState::Idle,
            selected_offsets: HashSet::new(),
            custom_scan_gen: 0,
            offset_preview: OffsetPreviewState::Idle,
            offset_preview_gen: 0,
            busy: None,
            language: LanguageStamp::new(),
            _subscriptions: subs,
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, LoadState::Idle) {
            self.load_displays(window, cx);
            self.reload(window, cx);
        }
    }

    fn load_displays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.displays(false).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(report) = task.await else { return };
            this.update_in(cx, |this, _, cx| {
                if let Some(m) = report
                    .displays
                    .iter()
                    .find(|d| d.primary)
                    .or(report.displays.first())
                    .and_then(|d| d.current.or_else(|| d.modes.first().copied()))
                    && m.width >= 640
                    && m.height >= 480
                {
                    // Prefer "My monitor" automatically when the user has a non-16:9 display.
                    let ratio = m.width as f64 / m.height as f64;
                    if (ratio - (16.0 / 9.0)).abs() > 0.05 {
                        this.aspect_preset = TargetPreset::AutoMonitor;
                    }
                }
                this.displays = Some(report);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load = LoadState::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_status(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(status) => {
                        this.sync_target_dropdown(&status, window, cx);
                        this.load = LoadState::Ready(Box::new(status));
                        this.scan_aspect_preset(window, cx);
                    }
                    Err(e) => {
                        this.load = LoadState::Failed(format!("{e:#}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn sync_target_dropdown(
        &mut self,
        status: &HexGameStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items: Vec<BinaryItem> = status.candidates.iter().map(candidate_item).collect();

        // Keep previously chosen file (or backed-up file) in the list even if it wasn't in top 32.
        if let Some(current) = self.selected_target.clone()
            && !items.iter().any(|i| i.path == current)
        {
            items.insert(0, custom_binary_item(&status.game_root, current));
        }

        // Default selection: first patched file if any, else recommended candidate.
        let chosen = self
            .selected_target
            .clone()
            .filter(|p| items.iter().any(|i| &i.path == p))
            .or_else(|| status.candidates.first().map(|c| c.path.clone()))
            .or_else(|| status.entries.first().map(|e| e.entry.abs_path.clone()));
        self.selected_target = chosen.clone();

        let sel_ix = chosen
            .as_ref()
            .and_then(|p| items.iter().position(|i| &i.path == p))
            .map(|ix| IndexPath::default().row(ix));
        self.binary_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_index(sel_ix, window, cx);
        });
    }

    pub(super) fn select_target(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_target = Some(path);
        self.custom_scan = ScanState::Idle;
        self.selected_offsets.clear();
        self.offset_preview = OffsetPreviewState::Idle;
        self.scan_aspect_preset(window, cx);
        cx.notify();
    }

    pub(super) fn choose_custom_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let root = match &self.load {
            LoadState::Ready(s) => s.game_root.clone(),
            _ => return,
        };
        let b = backend(cx);
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.hex.target.pick_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let check = b
                .spawn_blocking(move || {
                    let canon_root = std::fs::canonicalize(&root).ok()?;
                    let canon_path = std::fs::canonicalize(&path).ok()?;
                    canon_path.starts_with(&canon_root).then_some(canon_path)
                })
                .await
                .ok()
                .flatten();
            this.update_in(cx, |this, window, cx| {
                let Some(canon_path) = check else {
                    window.push_notification(
                        Notification::error(t("settings.hex.target.outside_folder")),
                        cx,
                    );
                    return;
                };
                this.selected_target = Some(canon_path.clone());
                if let LoadState::Ready(s) = &this.load {
                    let snap = (**s).clone();
                    this.sync_target_dropdown(&snap, window, cx);
                }
                this.select_target(canon_path, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn primary_monitor_dims(&self) -> Option<(u32, u32)> {
        self.displays
            .as_deref()
            .and_then(|r| r.displays.iter().find(|d| d.primary).or(r.displays.first()))
            .and_then(|d| d.current.or_else(|| d.modes.first().copied()))
            .filter(|m| m.width >= 640 && m.height >= 480)
            .map(|m| (m.width, m.height))
    }

    pub(super) fn target_aspect_dims(&self, cx: &Context<Self>) -> Option<(u32, u32)> {
        match self.aspect_preset {
            TargetPreset::AutoMonitor => self.primary_monitor_dims(),
            TargetPreset::Custom => {
                let w = self.custom_w.read(cx).value().trim().parse::<u32>().ok()?;
                let h = self.custom_h.read(cx).value().trim().parse::<u32>().ok()?;
                (w >= 320 && h >= 200).then_some((w, h))
            }
            other => other.fixed_dimensions(),
        }
    }

    pub(super) fn set_aspect_preset(
        &mut self,
        preset: TargetPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.aspect_preset = preset;
        if preset == TargetPreset::Custom
            && self.custom_w.read(cx).value().trim().is_empty()
            && let Some((w, h)) = self.primary_monitor_dims()
        {
            self.custom_w
                .update(cx, |i, cx| i.set_value(w.to_string(), window, cx));
            self.custom_h
                .update(cx, |i, cx| i.set_value(h.to_string(), window, cx));
        }
        cx.notify();
    }

    pub(super) fn set_aspect_base(
        &mut self,
        base: AspectBase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.aspect_base != base {
            self.aspect_base = base;
            self.scan_aspect_preset(window, cx);
        }
    }

    pub(super) fn scan_aspect_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            self.preset_scan = ScanState::Idle;
            return;
        };
        self.preset_scan_gen = self.preset_scan_gen.wrapping_add(1);
        let generation = self.preset_scan_gen;
        self.preset_scan = ScanState::Scanning;
        let b = backend(cx);
        let id = self.id.clone();
        let find = self.aspect_base.find_hex();
        let task = irori_ui::run(cx, async move { b.hex_patch_scan(&id, target, find).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                if this.preset_scan_gen != generation {
                    return;
                }
                this.preset_scan = match result {
                    Ok(scan) => ScanState::Ready(scan),
                    Err(e) => ScanState::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Populate the Custom Hex Patch card from the current Ultrawide preset so
    /// advanced users can inspect individual byte offsets before applying.
    pub(super) fn open_preset_in_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((w, h)) = self.target_aspect_dims(cx) else {
            return;
        };
        let find_hex = self.aspect_base.find_hex();
        let Ok(rep_hex) = self.aspect_base.replace_hex(w, h) else {
            return;
        };
        self.custom_mode = CustomMode::FindReplace;
        self.find_input
            .update(cx, |i, cx| i.set_value(find_hex, window, cx));
        self.replace_input
            .update(cx, |i, cx| i.set_value(rep_hex, window, cx));
        self.label_input.update(cx, |i, cx| {
            i.set_value(format!("Aspect {w}×{h}"), window, cx)
        });
        self.scan_custom(window, cx);
    }

    pub(super) fn scan_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let find = self.find_input.read(cx).value().to_string();
        if parse_hex_pattern(&find).is_err() {
            return;
        }
        self.custom_scan_gen = self.custom_scan_gen.wrapping_add(1);
        let generation = self.custom_scan_gen;
        self.custom_scan = ScanState::Scanning;
        self.selected_offsets.clear();
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { b.hex_patch_scan(&id, target, find).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                if this.custom_scan_gen != generation {
                    return;
                }
                match result {
                    Ok(scan) => {
                        this.selected_offsets = scan.matches.iter().map(|m| m.offset).collect();
                        this.custom_scan = ScanState::Ready(scan);
                    }
                    Err(e) => {
                        this.custom_scan = ScanState::Failed(format!("{e:#}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn preview_offset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let offset_hex = self.offset_input.read(cx).value().to_string();
        let replace = self.replace_input.read(cx).value().to_string();
        if parse_offset(&offset_hex).is_err() || parse_hex_pattern(&replace).is_err() {
            return;
        }
        self.offset_preview_gen = self.offset_preview_gen.wrapping_add(1);
        let generation = self.offset_preview_gen;
        self.offset_preview = OffsetPreviewState::Loading;
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move {
            b.hex_patch_preview_offset(&id, target, offset_hex, replace)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, _, cx| {
                if this.offset_preview_gen != generation {
                    return;
                }
                this.offset_preview = match result {
                    Ok(m) => OffsetPreviewState::Ready(m),
                    Err(e) => OffsetPreviewState::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn toggle_offset(&mut self, offset: u64, cx: &mut Context<Self>) {
        if !self.selected_offsets.remove(&offset) {
            self.selected_offsets.insert(offset);
        }
        cx.notify();
    }

    pub(super) fn selected_entry<'a>(
        &self,
        status: &'a HexGameStatus,
    ) -> Option<&'a HexFileStatus> {
        let sel = self.selected_target.as_ref()?;
        status.entries.iter().find(|e| &e.entry.abs_path == sel)
    }

    #[cfg(test)]
    pub(crate) fn set_status_for_test(
        &mut self,
        status: HexGameStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_target_dropdown(&status, window, cx);
        self.load = LoadState::Ready(Box::new(status));
        cx.notify();
    }
}

fn candidate_item(c: &HexCandidateBinary) -> BinaryItem {
    let mb = c.size_bytes as f64 / (1024.0 * 1024.0);
    let label = if c.recommended {
        format!("★ {} ({mb:.1} MiB)", c.rel_path)
    } else {
        format!("{} ({mb:.1} MiB)", c.rel_path)
    };
    BinaryItem {
        path: c.path.clone(),
        label: label.into(),
    }
}

fn custom_binary_item(game_root: &Path, path: PathBuf) -> BinaryItem {
    let rel = path
        .strip_prefix(game_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        });
    BinaryItem {
        path,
        label: rel.into(),
    }
}

pub(super) fn has_restorable_backup(entry: &HexFileStatus) -> bool {
    entry.backup_exists && entry.state != HexBackupState::Untouched
}
