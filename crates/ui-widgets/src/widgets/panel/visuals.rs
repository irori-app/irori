use super::*;
pub(super) struct Skin<'a> {
    pub layout: &'a Layout,
    pub desk: &'a Desk,
    pub game: Option<&'a Arc<GameInfo>>,
    pub banner: bool,
}
pub(super) fn gradient(d: Div, cx: &App) -> Div {
    use gpui_kit::{linear_color_stop, linear_gradient};
    d.bg(linear_gradient(
        135.,
        linear_color_stop(cx.theme().primary.opacity(0.32), 0.),
        linear_color_stop(cx.theme().secondary, 1.),
    ))
}
impl Skin<'_> {
    pub fn fit(&self) -> ObjectFit {
        match self.layout.fit {
            Fit::Cover => ObjectFit::Cover,
            Fit::Contain => ObjectFit::Contain,
            Fit::Fill => ObjectFit::Fill,
        }
    }
    fn rule(&self, g: &GameInfo) -> Frame {
        let id = g.id();
        self.desk
            .frames
            .get(id.key_str().as_str())
            .or_else(|| self.desk.frames.get(id.runner.id()))
            .copied()
            .unwrap_or(self.layout.frame)
    }
    pub fn description(&self, g: &GameInfo, cx: &App) -> String {
        let lib = crate::host::models(cx).library.read(cx);
        let mins = lib
            .user
            .playtime
            .get(g.id().key_str().as_str())
            .map_or(0, |r| r.total_minutes);
        let time = crate::host::format::playtime(mins);
        if self.rule(g) == Frame::Platform {
            return format!("{} · {time}", t("game.info.playtime"));
        }
        format!(
            "{} · {time}",
            crate::host::i18n::runner_name(&g.id().runner)
        )
    }
    pub fn frame(&self, cover: AnyElement, g: &GameInfo, cx: &mut App) -> Div {
        let id = g.id();
        let rule = self.rule(g);
        let mut d = div().relative().rounded_md().overflow_hidden().child(cover);
        if rule == Frame::Off {
            return d;
        }
        let accent = cx.theme().primary;
        if rule == Frame::Gradient {
            d = gradient(d.p_1(), cx);
        }
        if rule == Frame::Installed {
            d = d.border_2().border_color(if g.is_installed {
                accent
            } else {
                cx.theme().muted_foreground
            });
        }
        if matches!(rule, Frame::Platform | Frame::Logo) {
            let mut badge = div()
                .absolute()
                .bottom_0()
                .left_0()
                .max_w_full()
                .truncate()
                .px_1()
                .text_xs()
                .bg(cx.theme().background.opacity(0.86))
                .text_color(accent);
            if rule == Frame::Logo
                && let Some(url) = &g.art_logo
                && let Some(logo) = crate::host::components::art_img(url, 192, true, cx)
            {
                badge = badge.child(logo.w(rems(4.)).h(rems(1.5)).object_fit(ObjectFit::Contain));
            } else {
                badge = badge.child(crate::host::i18n::runner_name(&id.runner));
            }
            d = d.child(badge);
        }
        d
    }
    pub fn picture(&self, g: &Arc<GameInfo>, width: f32, n: usize, p: &Part, cx: &mut App) -> Div {
        let url = match p.value.as_str() {
            "logo" => &g.art_logo,
            "cover" => &g.art_cover,
            _ if self.banner => &g.art_background,
            _ => &g.art_wide,
        };
        let h = if self.desk.presentation() == Presentation::Dashboard
            && n == 1
            && p.source == Source::Selection
        {
            3.4
        } else if n == 1 {
            if p.source == Source::Picture { 6.5 } else { 3. }
        } else {
            2.
        };
        let height = h + if self.desk.grid && n == 1 {
            f32::from(self.layout.height - 1) * 8.
        } else {
            0.
        };
        let width = (width - 1.).max(1.);
        let spec = irori_packs::desktop::ImageSpec::for_slot(
            &self.desk.images,
            "widgets",
            None,
            self.layout.image,
        );
        let cover = if spec.source != GameImage::Auto {
            images::render(g, spec, (width, height), cx).into_any_element()
        } else if let Some(url) = url
            && let Some(art) =
                crate::host::components::art_img(url, if self.banner { 960 } else { 480 }, true, cx)
        {
            art.w(rems(width))
                .h(rems(height))
                .object_fit(self.fit())
                .into_any_element()
        } else {
            GameCover::new(g.clone())
                .shape(CoverShape::Banner)
                .width(rems(width))
                .height(rems(height))
                .animated_active(!crate::host::style::reduce_motion(cx))
                .into_any_element()
        };
        self.frame(cover, g, cx).flex_1().min_h_0().w_full()
    }
}

pub(super) fn dashboard_banner(
    part: &Part,
    index: usize,
    state: &Entity<Live>,
    game: Option<&Arc<GameInfo>>,
    radius: gpui_kit::Pixels,
    badge: bool,
    cx: &mut App,
) -> Option<Div> {
    if part.binding.is_some() || !part.value.is_empty() {
        return None;
    }
    let item = match part.source {
        Source::Selection => game?.clone(),
        Source::Resume => state.read(cx).values.get(index)?.games.first()?.clone(),
        _ => return None,
    };
    let url = item.wide_cover_art().or_else(|| item.cover_art())?;
    let photo = crate::host::components::art_img(url, 640, true, cx)?;
    let title = if part.source == Source::Resume || !part.title.is_empty() {
        caption(part)
    } else {
        item.title.clone().into()
    };
    let chip = div()
        .absolute()
        .bottom_2()
        .right_2()
        .max_w_full()
        .rounded_full()
        .px_3()
        .py_1()
        .bg(cx.theme().background.opacity(0.94))
        .text_color(cx.theme().foreground)
        .text_sm()
        .font_semibold()
        .truncate()
        .child(title);
    let mut banner = div()
        .relative()
        .size_full()
        .child(
            photo
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover),
        )
        .child(chip);
    if badge
        && part.source == Source::Resume
        && let Some(url) = item
            .art_square
            .as_deref()
            .or(item.art_icon.as_deref())
            .or_else(|| item.cover_art())
            .or_else(|| item.wide_cover_art())
        && let Some(icon) = crate::host::components::art_img(url, 128, true, cx)
            .or_else(|| crate::host::components::art_img(url, 640, true, cx))
    {
        banner = banner.child(
            div()
                .absolute()
                .left_2()
                .bottom_2()
                .rounded_lg()
                .shadow_md()
                .child(
                    icon.size(rems(3.6))
                        .rounded_lg()
                        .object_fit(ObjectFit::Cover),
                ),
        );
    }
    Some(div().size_full().child(action(
        banner,
        format!("banner-{index}"),
        item.title.clone().into(),
        Route::Game(item.id()),
        cx,
    )))
}
