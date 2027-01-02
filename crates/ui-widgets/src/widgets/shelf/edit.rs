use super::*;
#[derive(Clone, Copy)]
pub(super) enum Command {
    Toolbar,
    Edit,
    Save,
    Cancel,
    Undo,
    Redo,
    Pin,
    Size,
    Remove,
    Reserve,
    Move,
    NewFolder,
    Folder,
    Root,
    Media,
    ClearArt,
    Fit,
    Play,
    Action,
    Target,
    Back,
    Next,
}
pub fn next_mode(mode: Playback) -> Playback {
    match mode {
        Playback::Inherit => Playback::Still,
        Playback::Still => Playback::Hover,
        Playback::Hover => Playback::Focus,
        Playback::Focus => Playback::Visible,
        Playback::Visible => Playback::Inherit,
    }
}
pub fn mode_name(mode: Playback) -> SharedString {
    t(match mode {
        Playback::Inherit => "addons.shelf.inherit",
        Playback::Still => "settings.option.animated_artwork.off",
        Playback::Hover => "addons.shelf.hover",
        Playback::Focus => "addons.shelf.focus",
        Playback::Visible => "settings.option.animated_artwork.always",
    })
}
impl Deck {
    fn commit(&mut self, changed: Arrangement, cx: &mut Context<Self>) {
        if !changed.valid() {
            self.error = Some(t("addons.shelf.limit"));
            return;
        }
        if *self.local == changed {
            return;
        }
        if self.undo.len() >= 16 {
            self.undo.remove(0);
        }
        self.undo.push(self.local.clone());
        self.redo.clear();
        self.local = Arc::new(changed);
        self.rebuild(cx);
    }
    pub(super) fn place(&self, c: Card) -> Place {
        if let Some(s) = self.saved(c) {
            return s.clone();
        }
        let item = match c.kind {
            Kind::Game(i, _) => Item::Game(self.games[i].key_str().to_string()),
            Kind::Widget(i) => Item::Widget(plan::widget_key(&self.panel.tiles[i], i)),
            _ => Item::Space,
        };
        Place {
            item,
            folder: self.folder.clone(),
            cell: c.key(self.cols) as u16,
            size: plan::SIZES
                .iter()
                .position(|&s| s == (c.w, c.h))
                .unwrap_or_default() as u8,
            ..Place::default()
        }
    }
    fn change(&mut self, c: Card, op: impl FnOnce(&mut Place), cx: &mut Context<Self>) {
        if c.key(self.cols) >= 1800 {
            self.error = Some(t("addons.shelf.limit"));
            return;
        }
        let mut layout = (*self.local).clone();
        let sheet = layout.edit(self.panel.desk.shelf.recipe);
        let mut entry = self.place(c);
        op(&mut entry);
        if let Some(i) = c.saved {
            sheet[i] = entry
        } else {
            sheet.push(entry)
        }
        self.commit(layout, cx);
    }
    pub(super) fn relocate(&mut self, src: Card, dst: Card, cx: &mut Context<Self>) {
        if !self.editing || src.cell == dst.cell || src.kind == Kind::Empty {
            return;
        }
        if src.key(self.cols) >= 1800 || dst.key(self.cols) >= 1800 {
            self.error = Some(t("addons.shelf.limit"));
            return;
        }
        let mut layout = (*self.local).clone();
        let sheet = layout.edit(self.panel.desk.shelf.recipe);
        let mut a = self.place(src);
        let mut b = self.place(dst);
        if let Item::Folder(name) = &b.item
            && matches!(a.item, Item::Game(_) | Item::Media)
        {
            a.folder = name.clone();
            a.cell = 0;
            self.selection_key = None;
        } else {
            a.cell = dst.key(self.cols) as u16;
            b.cell = src.key(self.cols) as u16;
            if dst.kind != Kind::Empty {
                if let Some(i) = dst.saved {
                    sheet[i] = b
                } else {
                    sheet.push(b)
                }
            }
            self.focus_card(src);
            self.selected = dst.cell;
        }
        if let Some(i) = src.saved {
            sheet[i] = a
        } else {
            sheet.push(a)
        }
        self.commit(layout, cx)
    }
    pub(super) fn cancel(&mut self) {
        self.editing = false;
        self.local = self.original.clone();
        self.undo.clear();
        self.redo.clear();
        self.error = None;
        self.carry = None;
        self.linking = None;
    }
    fn choose(&mut self, c: Card, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.studio.open")),
        });
        let backend = crate::host::backend(cx);
        self.busy = true;
        let generation = self.generation;
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Ok(Ok(Some(paths))) = rx.await
                && let Some(file) = paths.into_iter().next()
            {
                Some(backend.spawn_blocking(move || media::import(&file)).await)
            } else {
                None
            };
            if let Err(e) = this.update_in(cx, |s, w, cx| {
                s.busy = false;
                if generation == s.generation
                    && s.editing
                    && let Some(result) = result
                {
                    if let Ok(Ok(k)) = result {
                        s.change(
                            c,
                            |p| {
                                if p.item == Item::Space {
                                    p.item = Item::Media
                                }
                                p.art = k;
                            },
                            cx,
                        )
                    } else {
                        s.error = Some(t("addons.shelf.file"))
                    }
                }
                s.focus.focus(w, cx);
                cx.notify()
            }) {
                tracing::debug!("Media picker closed: {e:#}")
            }
        })
        .detach()
    }
    pub(super) fn act(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        if self.busy {
            return;
        }
        w.focus(&self.focus, cx);
        self.error = None;
        let current = self.active();
        match cmd {
            Edit => {
                if !crate::host::models::viewer_mode(cx) {
                    self.editing = true;
                    self.rebuild(cx)
                }
            }
            Toolbar => w.dispatch_action(Box::new(irori_ui::hooks::addons::ToggleShelfToolbar), cx),
            Back => self.step(-1),
            Next => self.step(1),
            Root => self.enter(String::new(), cx),
            Cancel => {
                self.cancel();
                self.enter(String::new(), cx)
            }
            _ if !self.editing => return,
            Save => {
                if crate::host::models::viewer_mode(cx) {
                    return;
                }
                let value = self.local.clone();
                if value != self.original {
                    crate::host::state::enqueue_blocking(cx, move |b| {
                        b.settings
                            .update_app(|s| s.ui.library_arrangement = Some(value))
                    });
                    self.original = self.local.clone();
                }
                self.cancel();
                self.enter(String::new(), cx)
            }
            Undo | Redo => {
                let (from, to) = if matches!(cmd, Undo) {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                if let Some(v) = from.pop() {
                    to.push(std::mem::replace(&mut self.local, v));
                    if !self.folder.is_empty()
                        && !self
                            .sheet()
                            .iter()
                            .any(|p| matches!(&p.item,Item::Folder(n) if n==&self.folder))
                    {
                        self.folder.clear()
                    }
                    self.rebuild(cx);
                }
            }
            _ if current.is_none() => return,
            _ => {
                let Some(c) = current else { return };
                match cmd {
                    Size => self.change(c, |p| p.size = (p.size + 1) % 5, cx),
                    Pin => self.change(c, |_| {}, cx),
                    Move => self.carry = if self.carry.is_none() { Some(c) } else { None },
                    Reserve => self.change(c, |p| p.item = Item::Space, cx),
                    Media => self.choose(c, w, cx),
                    ClearArt => self.change(
                        c,
                        |p| {
                            p.art.clear();
                            p.crop = false;
                            p.play = Playback::Inherit;
                        },
                        cx,
                    ),
                    Fit => self.change(c, |p| p.crop = !p.crop, cx),
                    Play => self.change(c, |p| p.play = next_mode(p.play), cx),
                    Action => self.change(
                        c,
                        |p| {
                            p.stats = !p.stats;
                            p.target.clear()
                        },
                        cx,
                    ),
                    Target => {
                        self.linking = c.saved;
                        self.carry = None;
                    }
                    NewFolder => {
                        let name = self
                            .name
                            .read(cx)
                            .value()
                            .trim()
                            .chars()
                            .take(32)
                            .collect::<String>();
                        if name.is_empty()
                            || self
                                .sheet()
                                .iter()
                                .any(|v| matches!(&v.item,Item::Folder(n) if n==&name))
                        {
                            self.error = Some(t("addons.shelf.name"))
                        } else {
                            if let Item::Folder(old) = self.place(c).item {
                                let mut layout = (*self.local).clone();
                                for p in layout.edit(self.panel.desk.shelf.recipe) {
                                    if p.folder == old {
                                        p.folder.clone_from(&name);
                                    }
                                    if matches!(&p.item, Item::Folder(n) if n == &old) {
                                        p.item = Item::Folder(name.clone())
                                    }
                                }
                                self.commit(layout, cx)
                            } else {
                                self.change(c, |p| p.item = Item::Folder(name), cx);
                            }
                            self.name.update(cx, |n, cx| n.set_value("", w, cx));
                        }
                    }
                    Folder => {
                        if let Item::Folder(name) = self.place(c).item {
                            self.enter(name, cx)
                        }
                    }
                    Remove => {
                        if let Some(i) = c.saved {
                            let mut layout = (*self.local).clone();
                            let sheet = layout.edit(self.panel.desk.shelf.recipe);
                            let item = sheet.remove(i);
                            if let Item::Folder(name) = item.item {
                                for p in sheet {
                                    if p.folder == name {
                                        p.folder.clear()
                                    }
                                }
                            }
                            self.commit(layout, cx)
                        }
                    }
                    _ => {}
                }
            }
        }
        cx.notify()
    }
    pub(super) fn link(&mut self, c: Card, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.linking else {
            return false;
        };
        if let Kind::Game(i, _) = c.kind {
            let mut layout = (*self.local).clone();
            if let Some(place) = layout.edit(self.panel.desk.shelf.recipe).get_mut(index) {
                place.stats = false;
                place.target = self.games[i].key_str().to_string();
                self.linking = None;
                self.commit(layout, cx)
            }
        }
        true
    }
}
