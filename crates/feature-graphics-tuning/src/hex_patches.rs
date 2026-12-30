//! Per-game `Hex Editor` panel: guided Find & Replace / At Offset patching,
//! aspect ratio encoder, anti-cheat confirmation, and SHA-256
//! verified restore / post-update re-apply.

use irori_services_media_tuning::MediaTuningServiceExt as _;
mod actions;
mod render;
mod render_aspect;
mod render_backups;
mod render_custom;
mod render_preview;
#[cfg(test)]
mod review_tests;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectItem, SelectState};
use gpui_kit::{
    AppContext as _, Context, Entity, PathPromptOptions, SharedString, Subscription, Window,
};
use irori_core::GameId;
use irori_services_media_tuning::hex_patch::{
    AspectBase, HexBackupState, HexCandidateBinary, HexFileStatus, HexGameStatus, HexMatch,
    HexScanResult, parse_hex_pattern, parse_offset,
};
use irori_ui::backend;
use irori_ui::i18n::t;

use irori_ui::i18n::LanguageStamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CustomMode {
    FindReplace,
    AtOffset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AspectPreset {
    Detected,
    Uw21x9_1440,
    Uw21x9_1080,
    Suw32x9,
    Deck16x10,
    Custom,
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
    Dismissing,
}

pub struct HexPatchesPanel {
    pub(super) id: GameId,
    pub(super) load: LoadState,
    picked_targets: Vec<PathBuf>,
    pub(super) selected_target: Option<PathBuf>,
    pub(super) binary_select: Entity<SelectState<Vec<BinaryItem>>>,

    // Hex patch state
    pub(super) custom_mode: CustomMode,
    pub(super) find_input: Entity<InputState>,
    pub(super) replace_input: Entity<InputState>,
    pub(super) offset_input: Entity<InputState>,
    pub(super) label_input: Entity<InputState>,
    pub(super) custom_scan: ScanState,
    pub(super) selected_offsets: HashSet<u64>,
    custom_scan_gen: u64,
    last_scanned_find: String,
    pub(super) offset_preview: OffsetPreviewState,
    offset_preview_gen: u64,
    preview_replace: String,

    // Aspect ratio / ultrawide helper
    pub(super) preset_chosen: bool,
    pub(super) aspect_base: AspectBase,
    pub(super) aspect_preset: AspectPreset,
    pub(super) detected_display: Option<(u32, u32)>,
    pub(super) custom_w_input: Entity<InputState>,
    pub(super) custom_h_input: Entity<InputState>,

    pub(super) busy: Option<BusyOp>,
    pub(super) language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl HexPatchesPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let binary_select =
            cx.new(|cx| SelectState::new(Vec::<BinaryItem>::new(), None, window, cx));
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("39 8E E3 3F"));
        let replace_input = cx.new(|cx| InputState::new(window, cx).placeholder("8E E3 18 40"));
        let offset_input = cx.new(|cx| InputState::new(window, cx).placeholder("0x0024B810"));
        let label_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.hex.custom.name_placeholder"))
        });
        let custom_w_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("3840");
            s.set_value("3840", window, cx);
            s
        });
        let custom_h_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("1600");
            s.set_value("1600", window, cx);
            s
        });

        let mut subs = vec![cx.observe_window_bounds(window, |_, _, cx| cx.notify())];
        subs.push(cx.subscribe_in(
            &binary_select,
            window,
            |this, _, event: &SelectEvent<Vec<BinaryItem>>, _window, cx| {
                if let SelectEvent::Confirm(Some(path)) = event {
                    this.select_target(path.clone(), cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &find_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let cur = this.find_input.read(cx).value();
                    if cur.as_ref() != this.last_scanned_find {
                        this.custom_scan_gen = this.custom_scan_gen.wrapping_add(1);
                        this.custom_scan = ScanState::Idle;
                        this.selected_offsets.clear();
                        this.last_scanned_find.clear();
                    }
                    cx.notify();
                } else if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.scan_custom(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &replace_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    if this.replace_input.read(cx).value().as_ref() != this.preview_replace {
                        this.clear_preview_state();
                    }
                    cx.notify();
                } else if matches!(ev, InputEvent::PressEnter { .. }) {
                    match this.custom_mode {
                        CustomMode::FindReplace => this.scan_custom(window, cx),
                        CustomMode::AtOffset => this.preview_offset(window, cx),
                    }
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &offset_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.offset_preview_gen = this.offset_preview_gen.wrapping_add(1);
                    this.offset_preview = OffsetPreviewState::Idle;
                    cx.notify();
                } else if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.preview_offset(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &custom_w_input,
            window,
            |_this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &custom_h_input,
            window,
            |_this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));

        Self {
            id,
            load: LoadState::Idle,
            picked_targets: Vec::new(),
            selected_target: None,
            binary_select,
            custom_mode: CustomMode::FindReplace,
            find_input,
            replace_input,
            offset_input,
            label_input,
            custom_scan: ScanState::Idle,
            selected_offsets: HashSet::new(),
            custom_scan_gen: 0,
            last_scanned_find: String::new(),
            offset_preview: OffsetPreviewState::Idle,
            offset_preview_gen: 0,
            preview_replace: String::new(),
            preset_chosen: false,
            aspect_base: AspectBase::Ratio16x9Float,
            aspect_preset: AspectPreset::Uw21x9_1440,
            detected_display: None,
            custom_w_input,
            custom_h_input,
            busy: None,
            language: LanguageStamp::new(),
            _subscriptions: subs,
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.load, LoadState::Idle) {
            self.reload(window, cx);
        }
        if self.detected_display.is_none() {
            self.load_display_resolution(window, cx);
        }
    }

    fn load_display_resolution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.hw.displays(false).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(report) = task.await else {
                return;
            };
            let size = report
                .main()
                .and_then(|d| d.current.or_else(|| d.modes.first().copied()))
                .filter(|m| m.width >= 320 && m.height >= 200)
                .map(|m| (m.width, m.height));
            if let Some((w, h)) = size {
                this.update_in(cx, |this, _, cx| {
                    this.detected_display = Some((w, h));
                    if this.aspect_preset == AspectPreset::Uw21x9_1440 && !this.preset_chosen {
                        this.aspect_preset = AspectPreset::Detected;
                    }
                    cx.notify();
                })
                .ok();
            }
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

        for path in self
            .picked_targets
            .iter()
            .chain(status.entries.iter().map(|e| &e.entry.abs_path))
        {
            if !items.iter().any(|i| i.path == *path) {
                items.push(custom_binary_item(&status.game_root, path.clone()));
            }
        }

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

    pub(super) fn clear_preview_state(&mut self) {
        self.custom_scan_gen = self.custom_scan_gen.wrapping_add(1);
        self.custom_scan = ScanState::Idle;
        self.selected_offsets.clear();
        self.last_scanned_find.clear();
        self.preview_replace.clear();
        self.offset_preview_gen = self.offset_preview_gen.wrapping_add(1);
        self.offset_preview = OffsetPreviewState::Idle;
    }

    pub(super) fn select_target(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.selected_target = Some(path);
        self.clear_preview_state();
        cx.notify();
    }

    pub(super) fn select_target_with_dropdown(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.picked_targets.contains(&path) {
            self.picked_targets.push(path.clone());
        }
        self.selected_target = Some(path.clone());
        if let LoadState::Ready(s) = &self.load {
            let snap = (**s).clone();
            self.sync_target_dropdown(&snap, window, cx);
        }
        self.select_target(path, cx);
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
                .spawn(async move {
                    let canon_root = tokio::fs::canonicalize(&root).await.ok()?;
                    let canon_path = tokio::fs::canonicalize(&path).await.ok()?;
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
                this.select_target_with_dropdown(canon_path, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn scan_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            return;
        };
        let find = self.find_input.read(cx).value().to_string();
        let Ok(pat) = parse_hex_pattern(&find) else {
            return;
        };
        if !pat.has_concrete_byte() {
            return;
        }
        self.custom_scan_gen = self.custom_scan_gen.wrapping_add(1);
        let generation = self.custom_scan_gen;
        self.last_scanned_find = find.clone();
        self.preview_replace = self.replace_input.read(cx).value().to_string();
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
                        // Safety: if matches exceed the preview cap (64), do not
                        // pre-select partial matches so the user narrows the pattern
                        // or consciously picks specific offsets.
                        this.selected_offsets = if scan.total_matches > scan.matches.len() {
                            HashSet::new()
                        } else {
                            scan.matches.iter().map(|m| m.offset).collect()
                        };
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
        if parse_offset(&offset_hex).is_err() {
            return;
        }
        if !replace.trim().is_empty() && parse_hex_pattern(&replace).is_err() {
            return;
        }
        self.offset_preview_gen = self.offset_preview_gen.wrapping_add(1);
        let generation = self.offset_preview_gen;
        self.offset_preview = OffsetPreviewState::Loading;
        self.preview_replace = replace.clone();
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

    pub(super) fn aspect_target_resolution(&self, cx: &Context<Self>) -> Option<(u32, u32)> {
        match self.aspect_preset {
            AspectPreset::Detected => self.detected_display.or(Some((3440, 1440))),
            AspectPreset::Uw21x9_1440 => Some((3440, 1440)),
            AspectPreset::Uw21x9_1080 => Some((2560, 1080)),
            AspectPreset::Suw32x9 => Some((5120, 1440)),
            AspectPreset::Deck16x10 => Some((1280, 800)),
            AspectPreset::Custom => {
                let w = self
                    .custom_w_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .ok()?;
                let h = self
                    .custom_h_input
                    .read(cx)
                    .value()
                    .trim()
                    .parse::<u32>()
                    .ok()?;
                (w >= 320 && h >= 200).then_some((w, h))
            }
        }
    }

    pub(super) fn fill_aspect(&mut self, scan: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((w, h)) = self.aspect_target_resolution(cx) else {
            return;
        };
        let Ok(replace_hex) = self.aspect_base.replace_hex(w, h) else {
            return;
        };
        self.clear_preview_state();
        self.custom_mode = CustomMode::FindReplace;
        let find_hex = self.aspect_base.find_hex();
        let label = format!("{w}×{h} ({})", aspect_base_label(self.aspect_base));
        self.find_input
            .update(cx, |i, cx| i.set_value(find_hex, window, cx));
        self.replace_input
            .update(cx, |i, cx| i.set_value(replace_hex, window, cx));
        self.label_input
            .update(cx, |i, cx| i.set_value(label, window, cx));
        if scan && self.selected_target.is_some() {
            self.scan_custom(window, cx);
        } else {
            cx.notify();
        }
    }

    fn preview_current(&self, cx: &gpui_kit::App) -> bool {
        let LoadState::Ready(status) = &self.load else {
            return false;
        };
        if self.busy.is_some()
            || self.selected_target.is_none()
            || self
                .selected_entry(status)
                .is_some_and(|entry| entry.state == HexBackupState::ModifiedExternally)
            || self.replace_input.read(cx).value().as_ref() != self.preview_replace
        {
            return false;
        }
        let Ok(replace) = parse_hex_pattern(&self.preview_replace) else {
            return false;
        };
        if !replace.has_concrete_byte() {
            return false;
        }
        match self.custom_mode {
            CustomMode::FindReplace => {
                matches!(&self.custom_scan, ScanState::Ready(s) if !s.matches.is_empty() && !self.selected_offsets.is_empty())
                    && self.find_input.read(cx).value().as_ref() == self.last_scanned_find
                    && parse_hex_pattern(&self.last_scanned_find)
                        .is_ok_and(|pattern| pattern.len() == replace.len())
            }
            CustomMode::AtOffset => matches!(&self.offset_preview, OffsetPreviewState::Ready(m)
                if parse_offset(&self.offset_input.read(cx).value()).ok() == Some(m.offset) && m.matched.len()==replace.len()),
        }
    }

    pub(super) fn toggle_offset(&mut self, offset: u64, cx: &mut Context<Self>) {
        if !self.selected_offsets.remove(&offset) {
            self.selected_offsets.insert(offset);
        }
        cx.notify();
    }

    pub(super) fn select_all_offsets(&mut self, cx: &mut Context<Self>) {
        if let ScanState::Ready(scan) = &self.custom_scan {
            self.selected_offsets = scan.matches.iter().map(|m| m.offset).collect();
            cx.notify();
        }
    }

    pub(super) fn clear_selected_offsets(&mut self, cx: &mut Context<Self>) {
        self.selected_offsets.clear();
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

pub(super) fn aspect_base_label(base: AspectBase) -> &'static str {
    match base {
        AspectBase::Ratio16x9Float => "16:9 f32",
        AspectBase::Ratio16x9AltFloat => "16:9 alt",
        AspectBase::Ratio4x3Float => "4:3 f32",
        AspectBase::Ratio16x9Double => "16:9 f64",
        AspectBase::Fixed1080pU32 => "1080p u32",
        AspectBase::Fixed720pU32 => "720p u32",
    }
}

fn candidate_item(c: &HexCandidateBinary) -> BinaryItem {
    let size = irori_core::util::format_bytes(c.size_bytes);
    BinaryItem {
        path: c.path.clone(),
        label: format!("{} ({size})", c.rel_path).into(),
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
    entry.backup_exists && entry.state == HexBackupState::BackedUp
}
