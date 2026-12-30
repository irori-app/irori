use super::*;
impl Editor {
    pub(in crate::widgets::editor) fn special(&self, tile: &Tile, cx: &Context<Self>) -> Div {
        let l = &tile.layout;
        let p = &tile.parts[self.layer];
        let mut d = v_flex().w_full().gap_2();
        let mut choices = row();
        let modes: &[(&str, &str)] = match p.source {
            Source::Selection => &[
                ("", "addons.studio.banner"),
                ("logo", "library.edit.slot.logo"),
                ("cover", "settings.art.cover"),
                ("text", "addons.studio.text"),
            ],
            Source::Decor => &[
                ("", "addons.widgets.gradient"),
                ("—", "—"),
                ("{game}", "{game}"),
                ("{date} · {time}", "{date} · {time}"),
            ],
            Source::Rediscover => &[
                ("30", "30d"),
                ("90", "90d"),
                ("180", "180d"),
                ("new", "library.group.playtime.never"),
                ("paused", "addons.widgets.paused"),
                ("near", "80–99%"),
            ],
            _ => &[],
        };
        for (i, &(v, k)) in modes.iter().enumerate() {
            let text = if k.contains('.') { t(k) } else { k.into() };
            choices = choices.child(button(
                format!("mode-{i}"),
                text,
                p.value == v || (p.value.is_empty() && v == "90"),
                Edit::Value(v.to_owned()),
                cx,
            ));
        }
        if !modes.is_empty() {
            d = d.child(choices);
        }
        if p.source == Source::Media {
            d = d.child(button(
                "pick-art",
                "PNG · JPEG · GIF · WebP",
                !p.value.is_empty(),
                Edit::Choose,
                cx,
            ));
        }
        if matches!(p.source, Source::Latest | Source::Media | Source::Slideshow) {
            d = d.child(button(
                "auto-slide",
                t("addons.scene.motion"),
                l.motion,
                Edit::Set(Set::Layout(Layout {
                    motion: !l.motion,
                    ..l.clone()
                })),
                cx,
            ));
        }
        if matches!(
            p.source,
            Source::Media | Source::Picture | Source::Selection | Source::Slideshow
        ) {
            let mut fits = row();
            for (fit, k) in [
                (Fit::Cover, "library.sideload.match_fill"),
                (Fit::Contain, "ui.media.fit"),
                (Fit::Fill, "addons.scene.stretch"),
            ] {
                fits = fits.child(button(
                    format!("fit-{fit:?}"),
                    t(k),
                    fit == l.fit,
                    Edit::Set(Set::Layout(Layout { fit, ..l.clone() })),
                    cx,
                ));
            }
            d = d.child(fits);
        }
        if matches!(
            p.source,
            Source::Pin
                | Source::Resume
                | Source::Shelf
                | Source::Extension
                | Source::Selection
                | Source::Random
                | Source::Rediscover
                | Source::Picture
                | Source::Slideshow
        ) {
            let mut frames = row().child(label(t("addons.widgets.frame")));
            for (frame, k) in [
                (Frame::Off, "library.look.reset"),
                (Frame::Platform, "settings.detail_rows.platform"),
                (Frame::Installed, "library.chips.installed"),
                (Frame::Logo, "library.edit.slot.logo"),
                (Frame::Gradient, "addons.widgets.gradient"),
            ] {
                frames = frames.child(button(
                    format!("frame-{frame:?}"),
                    t(k),
                    l.frame == frame,
                    Edit::Set(Set::Layout(Layout { frame, ..l.clone() })),
                    cx,
                ));
            }
            d = d.child(frames);
            if matches!(p.source, Source::Pin | Source::Picture) && !p.value.is_empty() {
                let lib = irori_ui::models(cx).library.read(cx);
                if let Some(g) = lib.snapshot.games.iter().take(256).find(|g| {
                    !lib.is_hidden(&g.id())
                        && (g.title.eq_ignore_ascii_case(&p.value)
                            || g.id().key_str().as_str() == p.value)
                }) {
                    let mut rules = row();
                    for (key, title) in [
                        (g.id().key_str().to_string(), g.title.clone()),
                        (
                            g.id().runner.id().to_owned(),
                            g.id().runner.store_name().to_owned(),
                        ),
                    ] {
                        if key.chars().count() <= 128 {
                            let on = self.panel.desk.frames.contains_key(&key);
                            rules = rules.child(button(
                                format!("rule-{key}"),
                                title,
                                on,
                                Edit::Set(Set::Frame(key, if on { Frame::Off } else { l.frame })),
                                cx,
                            ));
                        }
                    }
                    d = d.child(rules);
                }
            }
        }
        d
    }
}
