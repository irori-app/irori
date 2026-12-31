use super::*;
use irori_packs::{
    scenes::Preset,
    share::studio::{PackVersion, ReleaseStep},
};

pub(super) const STARTERS: [(&str, Preset); 4] = [
    ("addons.scene.blank", Preset::Blank),
    ("bigpicture.layout.cinema", Preset::Cinema),
    ("bigpicture.layout.compact", Preset::Compact),
    ("addons.studio.split", Preset::Showcase),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Current,
    Aurora,
    Browse,
    New(usize),
    Copy(usize),
    Turn(bool),
    Open,
    Files,
    Advance(ReleaseStep),
    Cancel,
    Replace,
}

impl State {
    pub(in crate::appearance) fn browse(&mut self, items: Vec<(String, String)>) {
        if !items.is_empty() {
            self.region = 2;
            self.index = usize::from(items.len() > 1);
        }
        self.copy_at = 0;
        self.choices = Some(items);
    }

    fn turn(&mut self, next: bool) {
        if let Some(n) = self.choices.as_ref().map(Vec::len).filter(|&n| n > 1) {
            self.copy_at = (self.copy_at + if next { 1 } else { n - 1 }) % n;
            self.index = 1;
            self.region = 2;
        }
    }

    // Pointer, keyboard and gamepad share the same command order.
    fn project_rows(&self, version: Option<PackVersion>) -> Vec<Vec<Pick>> {
        use Pick::*;
        if self.pending.is_some() {
            return vec![vec![Cancel, Replace]];
        }
        let mut rows = vec![
            vec![Current, Aurora, Browse],
            (0..STARTERS.len()).map(New).collect(),
        ];
        if let Some(items) = &self.choices {
            match items.len() {
                0 => (),
                1 => rows.push(vec![Copy(0)]),
                _ => rows.push(vec![Turn(false), Copy(self.copy_at), Turn(true)]),
            }
        }
        rows.push(vec![Open, Files]);
        if version.is_some() {
            rows.push(vec![
                Advance(ReleaseStep::Patch),
                Advance(ReleaseStep::Minor),
                Advance(ReleaseStep::Major),
            ]);
        }
        rows
    }
    fn pick_label(
        &self,
        pick: Pick,
        version: Option<PackVersion>,
    ) -> Option<(SharedString, SharedString)> {
        Some(match pick {
            Pick::Current => ("studio-current".into(), t("ui.exe_picker.badge_current")),
            Pick::Aurora => ("studio-template".into(), "Aurora".into()),
            Pick::Browse => ("studio-copy".into(), t("addons.studio.copy")),
            Pick::New(i) => {
                let id = [
                    "studio-new-blank",
                    "studio-new-cinema",
                    "studio-new-compact",
                    "studio-new-showcase",
                ]
                .get(i)?;
                let (key, _) = STARTERS.get(i)?;
                ((*id).into(), t(key))
            }
            Pick::Advance(step) => {
                let (id, label) = match step {
                    ReleaseStep::Patch => ("studio-patch", t("addons.studio.patch")),
                    ReleaseStep::Minor => ("studio-minor", t("addons.studio.minor")),
                    ReleaseStep::Major => ("studio-major", t("addons.studio.major")),
                };
                let next = version?
                    .next(step)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "—".into());
                (id.into(), format!("{label} · {next}").into())
            }
            Pick::Open => ("studio-load".into(), t("addons.studio.open")),
            Pick::Files => (
                "studio-files".into(),
                format!(
                    "{} {}",
                    if self.restore_media { "✓" } else { "○" },
                    t("addons.studio.restore")
                )
                .into(),
            ),
            Pick::Turn(false) => ("studio-previous".into(), "‹".into()),
            Pick::Turn(true) => ("studio-next".into(), "›".into()),
            Pick::Copy(i) => {
                let items = self.choices.as_ref()?;
                let (title, _) = items.get(i)?;
                let mut short: String = title.chars().take(34).collect();
                if short.len() < title.len() {
                    short.push('…');
                }
                (
                    format!("studio-copy-{i}").into(),
                    format!("{}/{} · {short}", i + 1, items.len()).into(),
                )
            }
            Pick::Cancel => ("studio-no".into(), t("settings.common.cancel")),
            Pick::Replace => ("studio-yes".into(), t("settings.addons.action.apply")),
        })
    }
}

impl Sheet {
    pub(super) fn propose(
        &mut self,
        name: SharedString,
        d: Design,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !d.draft.scope.desktop() {
            notify_error(
                t("addons.share.wrong"),
                &anyhow::anyhow!("Theme Studio requires a desktop project"),
                w,
                cx,
            );
            return;
        }
        let d = desktop_project(d);
        let label = self.name.read(cx).value();
        if self.session.is_dirty() || label.as_ref() != self.session.current().draft.name {
            if let Some(s) = &mut self.studio {
                s.pending = Some((name, d));
                s.index = 0;
                s.region = 0;
                s.focus.focus(w, cx);
            }
            cx.notify();
        } else {
            self.begin(name, d, w, cx);
        }
    }
    fn begin(&mut self, name: SharedString, d: Design, w: &mut Window, cx: &mut Context<Self>) {
        self.name
            .update(cx, |v, cx| v.set_value(d.draft.name.clone(), w, cx));
        self.saved_name = None;
        self.session = Session::new(d);
        if let Some(s) = &mut self.studio {
            s.source = name;
            s.index = 0;
            s.region = 0;
            s.focus.focus(w, cx);
            s.work = Default::default();
            s.restore_media = false;
            s.pending = None;
            s.choices = None;
        }
        self.edit(cx);
    }
    fn copies(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.work(
            w,
            cx,
            move || {
                Ok(b.packs
                    .inventory()
                    .entries()
                    .iter()
                    .filter_map(|entry| {
                        let m = &entry.manifest;
                        (m.supports_surface(irori_packs::PackTarget::Desktop)
                            && Design::can_copy(m))
                        .then(|| (m.name.clone(), m.id.clone()))
                    })
                    .collect())
            },
            |ed, items, w, cx| {
                if let Some(s) = &mut ed.studio
                    && s.pane == Page::Start
                {
                    s.browse(items);
                    s.focus.focus(w, cx);
                }
            },
        );
    }

    fn copy_project(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.work(
            w,
            cx,
            move || {
                // Re-read the inventory on selection. An update may have changed
                // permissions since we listed the eligible project names.
                let inventory = b.packs.inventory();
                let m = &inventory
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("theme unavailable"))?
                    .manifest;
                Ok((format!("{} · {}", m.name, m.id), Design::copy(m)?))
            },
            |ed, (name, design), w, cx| ed.propose(name.into(), design, w, cx),
        );
    }

    pub(super) fn pick_project(&mut self, pick: Pick, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        if self.busy
            || s.pane != Page::Start
            || s.pending.is_some() != matches!(pick, Pick::Cancel | Pick::Replace)
        {
            return;
        }
        match pick {
            Pick::Cancel => {
                s.pending = None;
                s.region = 0;
                s.index = 0;
            }
            Pick::Replace => {
                if let Some((name, d)) = s.pending.take() {
                    self.begin(name, d, w, cx);
                }
            }
            Pick::Current => {
                let d = s.current.clone();
                self.propose(t("ui.exe_picker.badge_current"), d, w, cx);
            }
            Pick::Aurora => self.work(w, cx, Design::template, |ed, d, w, cx| {
                ed.propose("Aurora".into(), d, w, cx)
            }),
            Pick::New(i) => {
                let Some(&(key, preset)) = STARTERS.get(i) else {
                    return;
                };
                self.work(
                    w,
                    cx,
                    move || Design::starter(preset),
                    move |ed, d, w, cx| ed.propose(t(key), d, w, cx),
                );
            }
            Pick::Browse => {
                s.region = 0;
                s.index = 2;
                if s.choices.take().is_none() {
                    self.copies(w, cx);
                }
            }
            Pick::Turn(next) => {
                s.turn(next);
                s.focus.focus(w, cx);
            }
            Pick::Copy(i) => {
                if let Some((_, id)) = s.choices.as_ref().and_then(|c| c.get(i)) {
                    let id = id.clone();
                    self.copy_project(id, w, cx);
                }
            }
            Pick::Advance(step) => {
                if self.session.change(|d| d.advance(step)) {
                    // A pointer press and a gamepad press should leave focus
                    // on the same choice, never on a replacement project.
                    let rows = s.project_rows(self.session.current().pack_version());
                    if let Some((index, row)) = rows.iter().enumerate().next_back()
                        && let Some(col) = row.iter().position(|item| *item == pick)
                    {
                        s.region = index;
                        s.index = col;
                    }
                    s.focus.focus(w, cx);
                    self.edit(cx);
                }
            }
            Pick::Open => self.load_draft(w, cx),
            Pick::Files => s.restore_media = !s.restore_media,
        }
        cx.notify();
    }

    pub(super) fn project_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        if s.pane != Page::Start || self.busy {
            return false;
        }
        let rows = s.project_rows(self.session.current().pack_version());
        s.region = s.region.min(rows.len() - 1);
        let n = rows[s.region].len();
        s.index = s.index.min(n - 1);
        match key {
            "left" | "right" if rows[s.region].iter().any(|p| matches!(p, Pick::Copy(_))) => {
                s.turn(key == "right");
            }
            "up" | "down" | "pageup" | "pagedown" => {
                let size = rows.len();
                s.region = match key {
                    "up" => (s.region + size - 1) % size,
                    "down" => (s.region + 1) % size,
                    "pageup" => 0,
                    _ => size - 1,
                };
                s.index = rows[s.region]
                    .iter()
                    .position(|p| matches!(p, Pick::Copy(_)))
                    .unwrap_or_else(|| s.index.min(rows[s.region].len() - 1));
            }
            "left" | "right" => s.index = (s.index + if key == "left" { n - 1 } else { 1 }) % n,
            "backspace" | "escape" if s.pending.is_some() => {
                self.pick_project(Pick::Cancel, w, cx);
                return true;
            }
            "space" | "enter" => {
                let pick = rows[s.region][s.index];
                self.pick_project(pick, w, cx);
                return true;
            }
            _ => return false,
        }
        s.focus.focus(w, cx);
        cx.notify();
        true
    }

    pub(super) fn projects(&self, s: &State, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex().w_full().gap_2();
        if let Some((name, _)) = &s.pending {
            body = body.child(muted(
                cx,
                format!("{} · {}", t("addons.studio.replace"), name),
            ));
        }
        if s.pending.is_none() && !self.recent.is_empty() {
            body = body.child(self.recents(cx))
        }
        let version = self.session.current().pack_version();
        for (r, line) in s.project_rows(version).into_iter().enumerate() {
            let mut commands = Vec::with_capacity(line.len());
            let caption = match (line.first(), version) {
                (Some(Pick::Advance(_)), Some(current)) => {
                    Some(format!("{} · {current}", t("addons.studio.pack_version")).into())
                }
                _ => None,
            };
            for (col, pick) in line.into_iter().enumerate() {
                let Some((id, label)) = s.pick_label(pick, version) else {
                    continue;
                };
                let unavailable = matches!(pick, Pick::Advance(step) if version.and_then(|v|v.next(step)).is_none());
                let selected = if s.focus.is_focused(w) {
                    s.region == r && s.index == col
                } else {
                    pick == Pick::Browse && s.choices.is_some()
                };
                let hint = match pick {
                    Pick::Advance(_) => Some(
                        format!(
                            "{} · {label}. {}",
                            t("addons.studio.pack_version"),
                            t("addons.studio.same_name")
                        )
                        .into(),
                    ),
                    Pick::Turn(next) => Some(t(if next {
                        "ui.collections.next"
                    } else {
                        "ui.collections.previous"
                    })),
                    Pick::Copy(i) => s
                        .choices
                        .as_ref()
                        .and_then(|items| items.get(i))
                        .map(|(title, id)| format!("{title} · {id}").into()),
                    _ => None,
                };
                let toggled = match pick {
                    Pick::Browse => Some(s.choices.is_some()),
                    Pick::Files => Some(s.restore_media),
                    _ => None,
                };
                commands.push(row::Command {
                    action: row::Action::Project(pick),
                    id,
                    label,
                    hint,
                    selected,
                    toggled,
                    disabled: self.busy || unavailable,
                });
            }
            body = body.child(row::commands(
                ("studio-commands", r).into(),
                caption,
                commands,
                w,
                cx,
            ));
            if r == 2
                && let Some((_, id)) = s.choices.as_ref().and_then(|items| items.get(s.copy_at))
            {
                body = body.child(muted(cx, id.clone()).debug_selector(|| "studio-copy-id".into()));
            }
            if r == 0 && s.pending.is_none() && s.choices.as_ref().is_some_and(Vec::is_empty) {
                body = body.child(muted(cx, t("addons.studio.no_copy")));
            }
        }
        if s.pending.is_none() {
            if crate::host::style::visible_size(w).width / w.rem_size() >= 70. {
                return h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(body.flex_1().min_w_0())
                    .child(
                        div()
                            .w(gpui_kit::relative(0.42))
                            .min_w_0()
                            .pl_4()
                            .border_l_1()
                            .border_color(cx.theme().border)
                            .child(self.choose(cx)),
                    )
                    .into_any_element();
            }
            body = body.child(self.choose(cx));
        }
        body.into_any_element()
    }
    fn load_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let files = self
            .studio
            .as_mut()
            .is_some_and(|s| std::mem::take(&mut s.restore_media));
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.studio.open")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |ed, w, cx| {
                ed.busy = false;
                cx.notify();
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    ed.read_project(path, files, w, cx);
                }
            }) {
                tracing::debug!("studio closed: {err:#}");
            }
        })
        .detach();
    }
    pub(in crate::appearance) fn read_project(
        &mut self,
        path: std::path::PathBuf,
        files: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.recent.clone();
        self.work(
            w,
            cx,
            move || {
                let project = Design::load(&path, files)?;
                let recent = recent::updated(&previous, &path, &project);
                recent::store(&recent);
                Ok((project, recent))
            },
            |ed, (d, items), w, cx| {
                ed.recent = items;
                if ed.studio.as_ref().is_some_and(|s| s.welcome) {
                    ed.change_page(Page::Start, w, cx)
                }
                ed.propose(t("addons.studio.project"), d, w, cx)
            },
        );
    }
    pub(in crate::appearance) fn save_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut d = self.session.current().clone();
        d.draft.name = self.name.read(cx).value().to_string();
        self.save_file(&d.draft_filename(), move |p| d.save_new(p), w, cx);
    }
    pub(super) fn save_file(
        &mut self,
        suggested: &str,
        save: impl FnOnce(&Path) -> Result<()> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let draft = suggested.ends_with(".irori-draft");
        let rx = cx.prompt_for_new_path(Path::new("."), Some(suggested));
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |ed, w, cx| {
                ed.busy = false;
                cx.notify();
                if let Ok(Ok(Some(path))) = result {
                    let name = path
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let recent =
                        draft.then(|| recent::updated(&ed.recent, &path, ed.session.current()));
                    let saved_rev = ed.session.revision();
                    let saved_name = draft.then(|| ed.name.read(cx).value().to_string());
                    ed.work(
                        w,
                        cx,
                        move || {
                            save(&path)?;
                            if let Some(items) = &recent {
                                recent::store(items);
                            }
                            Ok(recent)
                        },
                        move |ed, items, w, cx| {
                            if let Some(items) = items {
                                ed.recent = items;
                                if ed.session.revision() == saved_rev {
                                    ed.session.mark_saved();
                                    ed.saved_name = saved_name;
                                }
                            }
                            notify_success(name, w, cx)
                        },
                    );
                }
            }) {
                tracing::debug!("studio closed: {err:#}");
            }
        })
        .detach();
    }
}
