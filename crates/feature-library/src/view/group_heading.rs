//! Grouped-section heading rendering (status, category, store, console SVG,
//! platform, company, year, playtime, size, and Wine prefix).

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div, rems,
};
use irori_ui::components::SystemLogo;
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{models, play_status};

use super::LibraryView;
use crate::filter::{self, GroupKind};
use crate::grid;

impl LibraryView {
    /// A section's heading: its status dot, console SVG logo, category icon,
    /// or fact icon, followed by its name and game count.
    pub(super) fn render_group_heading(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.frame.groups.get(ix) else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let icon_mark = |icon, color| Icon::new(icon).small().text_color(color).into_any_element();
        let (mark, name): (AnyElement, SharedString) = match group.kind.clone() {
            GroupKind::Status(status) => (
                div()
                    .flex_none()
                    .size_2()
                    .rounded_full()
                    .bg(play_status::color(status, cx))
                    .into_any_element(),
                play_status::label(status),
            ),
            GroupKind::Category(Some((category, name))) => {
                let user = &models(cx).library.read(cx).user;
                let look = user.category_look(&category);
                let colour =
                    irori_ui::categories::colour(look.colour.as_deref(), cx).unwrap_or(c.muted);
                (
                    icon_mark(
                        irori_ui::categories::icon_for(&category, look.icon.as_deref()),
                        colour,
                    ),
                    SharedString::from(name.to_string()),
                )
            }
            GroupKind::System(Some(id)) => {
                let mark = SystemLogo::of(&id, rems(2.0), rems(1.1))
                    .map(IntoElement::into_any_element)
                    .unwrap_or_else(|| icon_mark(IconName::Joystick, c.muted));
                let label: SharedString = irori_engines::systems::get(&id)
                    .map(|s| s.name.clone().into())
                    .unwrap_or_else(|| id.to_string().into());
                (mark, label)
            }
            other => {
                let (icon, label): (IconName, SharedString) = match other {
                    GroupKind::Mode(mode) => (
                        mode.map_or_else(
                            irori_ui::game_mode::unknown_icon,
                            irori_ui::game_mode::icon,
                        ),
                        mode.map_or_else(
                            irori_ui::game_mode::unknown_label,
                            irori_ui::game_mode::label,
                        ),
                    ),
                    GroupKind::Genre(genre) => (
                        IconName::Tag,
                        genre.map_or_else(|| t("library.group.no_genre"), |g| g.to_string().into()),
                    ),
                    GroupKind::Store(runner) => {
                        (IconName::Store, irori_ui::i18n::runner_name(&runner))
                    }
                    GroupKind::System(None) => (IconName::Monitor, t("library.group.no_system")),
                    GroupKind::Platform(p) => (IconName::Monitor, filter::platform_label(p).into()),
                    GroupKind::Company(company, name) => {
                        let (icon, unknown) = match company {
                            filter::Company::Developer => {
                                (IconName::Building2, "library.group.no_developer")
                            }
                            filter::Company::Publisher => {
                                (IconName::Megaphone, "library.group.no_publisher")
                            }
                        };
                        (
                            icon,
                            name.map_or_else(|| t(unknown), |n| n.to_string().into()),
                        )
                    }
                    GroupKind::Year(year) => (
                        IconName::CalendarDays,
                        year.map_or_else(|| t("library.group.no_year"), |y| y.to_string().into()),
                    ),
                    GroupKind::Playtime(band) => (IconName::Clock, band.label().into()),
                    GroupKind::Size(band) => (IconName::HardDrive, band.label().into()),
                    GroupKind::Prefix(key, name) => (
                        IconName::Wine,
                        if key == irori_services_prefixes::grouping::OWN_PREFIX_KEY {
                            t("library.group.prefix.own")
                        } else if key == irori_services_prefixes::grouping::NO_PREFIX_KEY {
                            t("library.group.prefix.none")
                        } else {
                            name.map_or_else(|| key.into(), |n| n.to_string().into())
                        },
                    ),
                    GroupKind::Category(None) => (IconName::Tag, t("library.filter.uncategorized")),
                    GroupKind::Status(_)
                    | GroupKind::Category(Some(_))
                    | GroupKind::System(Some(_)) => unreachable!(),
                };
                (icon_mark(icon, c.muted), label)
            }
        };
        h_flex()
            .h(rems(grid::HEADING_REM))
            .px(rems(grid::EDGE_REM))
            .pb_2()
            .items_end()
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(mark)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded_md()
                            .bg(c.secondary)
                            .text_xs()
                            .text_color(c.muted)
                            .child(group.range.len().to_string()),
                    ),
            )
            .into_any_element()
    }
}
