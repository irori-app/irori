//! Pure AST mapping from validated [`irori_extensions::ui_slot::surface`]
//! nodes to [`irori_ui::components::ext_slot::surface`] UI-kit descriptors.

use irori_extensions::ui_slot::surface::{
    BackgroundFit, BackgroundImage, ButtonVariant, ChartKind, ExtSurface, LayoutAlign,
    LayoutBackground, LayoutDirection, LayoutJustify, LayoutStyle, SegmentVariant, SelectOption,
    SurfaceNode, SurfaceSize, SurfaceTone,
};
use irori_ui::components::ext_slot::surface::{
    ExtSurfaceNode, ExtSurfaceSpec, SurfaceBgImage, SurfaceChartKind, SurfaceChartSeries,
    SurfaceExternalItem, SurfaceImageFit, SurfaceLayoutStyle, SurfaceListItem, SurfaceOption,
    SurfaceSegmentVariant,
};
use irori_ui::components::{CapsuleBtnVariant, PillTone};

fn map_tone(t: SurfaceTone) -> PillTone {
    match t {
        SurfaceTone::Neutral | SurfaceTone::Muted => PillTone::Neutral,
        SurfaceTone::Accent => PillTone::Primary,
        SurfaceTone::Success => PillTone::Success,
        SurfaceTone::Warning => PillTone::Warning,
        SurfaceTone::Danger => PillTone::Danger,
    }
}

fn map_btn_variant(v: ButtonVariant) -> CapsuleBtnVariant {
    match v {
        ButtonVariant::Primary => CapsuleBtnVariant::Primary,
        ButtonVariant::Secondary | ButtonVariant::Outline => CapsuleBtnVariant::Outline,
        ButtonVariant::Ghost => CapsuleBtnVariant::Ghost,
        ButtonVariant::Danger => CapsuleBtnVariant::Danger,
    }
}

fn map_size_code(s: SurfaceSize) -> u8 {
    match s {
        SurfaceSize::Sm => 0,
        SurfaceSize::Md => 1,
        SurfaceSize::Lg => 2,
    }
}

fn map_bg(bg: &BackgroundImage) -> SurfaceBgImage {
    SurfaceBgImage {
        src: bg.src.clone(),
        fit: match bg.fit {
            BackgroundFit::Cover => SurfaceImageFit::Cover,
            BackgroundFit::Contain => SurfaceImageFit::Contain,
            BackgroundFit::Fill => SurfaceImageFit::Fill,
        },
        opacity: bg.opacity,
    }
}

fn map_layout(s: &LayoutStyle) -> SurfaceLayoutStyle {
    SurfaceLayoutStyle {
        row: s.direction == LayoutDirection::Row,
        align: match s.align {
            LayoutAlign::Stretch => 0,
            LayoutAlign::Start => 1,
            LayoutAlign::Center => 2,
            LayoutAlign::End => 3,
        },
        justify: match s.justify {
            LayoutJustify::Start => 0,
            LayoutJustify::Center => 1,
            LayoutJustify::End => 2,
            LayoutJustify::Between => 3,
        },
        wrap: s.wrap,
        min_item_width: s.min_item_width,
        gap_px: s.gap,
        padding_px: s.padding,
        max_width_px: s.max_width,
        min_height_px: s.min_height,
        grow: s.grow,
        basis_px: s.basis,
        background: match s.background {
            LayoutBackground::None => 0,
            LayoutBackground::Panel => 1,
            LayoutBackground::Card => 2,
            LayoutBackground::Accent => 3,
        },
        border: s.border,
        radius_px: s.radius,
    }
}

/// Convert a validated [`SurfaceNode`] into a pure UI-kit [`ExtSurfaceNode`].
pub fn surface_node_to_ui(node: &SurfaceNode) -> ExtSurfaceNode {
    match node {
        SurfaceNode::Layout {
            id,
            style,
            background_image,
            children,
        } => ExtSurfaceNode::Layout {
            id: id.clone(),
            style: map_layout(style),
            background_image: background_image.as_ref().map(map_bg),
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Disclosure {
            id,
            title,
            open,
            children,
        } => ExtSurfaceNode::Disclosure {
            id: id.clone(),
            title: title.clone().into(),
            open: *open,
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Stack { gap, children, .. } => ExtSurfaceNode::Stack {
            gap_px: gap.pixels(),
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Row {
            gap,
            wrap,
            children,
            ..
        } => ExtSurfaceNode::Row {
            gap_px: gap.pixels(),
            wrap: *wrap,
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Section {
            title,
            description,
            children,
            ..
        } => ExtSurfaceNode::Section {
            title: title.clone().into(),
            description: description.clone().map(Into::into),
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Card {
            title,
            tone,
            background_image,
            children,
            ..
        } => ExtSurfaceNode::Card {
            title: title.clone().map(Into::into),
            tone: map_tone(*tone),
            background_image: background_image.as_ref().map(map_bg),
            children: children.iter().map(surface_node_to_ui).collect(),
        },
        SurfaceNode::Tabs { id, active, tabs } => ExtSurfaceNode::Tabs {
            id: id.clone(),
            active: active.clone(),
            tabs: tabs
                .iter()
                .map(|t| {
                    (
                        t.id.clone(),
                        t.label.clone().into(),
                        t.icon.clone(),
                        t.body.iter().map(surface_node_to_ui).collect(),
                    )
                })
                .collect(),
        },
        SurfaceNode::Divider { .. } => ExtSurfaceNode::Divider,
        SurfaceNode::Spacer { size, .. } => ExtSurfaceNode::Spacer {
            rems_size: match size {
                SurfaceSize::Sm => 0.35,
                SurfaceSize::Md => 0.75,
                SurfaceSize::Lg => 1.25,
            },
        },
        SurfaceNode::Text {
            text,
            tone,
            size,
            bold,
            ..
        } => ExtSurfaceNode::Text {
            text: text.clone().into(),
            tone: map_tone(*tone),
            muted: *tone == SurfaceTone::Muted,
            size: map_size_code(*size),
            bold: *bold,
        },
        SurfaceNode::Rich { id, markdown } => ExtSurfaceNode::Rich {
            id: id.clone(),
            markdown: markdown.clone().into(),
        },
        SurfaceNode::Image { src, alt, size, .. } => ExtSurfaceNode::Image {
            src: src.clone(),
            alt: alt.clone().map(Into::into),
            height_rem: match size {
                SurfaceSize::Sm => 5.0,
                SurfaceSize::Md => 9.5,
                SurfaceSize::Lg => 14.0,
            },
        },
        SurfaceNode::Video { src, size, .. } => ExtSurfaceNode::Video {
            src: src.clone(),
            height_rem: match size {
                SurfaceSize::Sm => 6.0,
                SurfaceSize::Md => 10.5,
                SurfaceSize::Lg => 15.0,
            },
        },
        SurfaceNode::Icon {
            name, tone, size, ..
        } => ExtSurfaceNode::Icon {
            name: name.clone(),
            tone: map_tone(*tone),
            size: map_size_code(*size),
        },
        SurfaceNode::Badge {
            text, tone, icon, ..
        } => ExtSurfaceNode::Badge {
            text: text.clone().into(),
            tone: map_tone(*tone),
            icon: icon.clone(),
        },
        other => map_data_node(other),
    }
}

fn map_data_node(node: &SurfaceNode) -> ExtSurfaceNode {
    match node {
        SurfaceNode::Kv { items, .. } => ExtSurfaceNode::Kv {
            items: items
                .iter()
                .map(|p| {
                    (
                        p.label.clone().into(),
                        p.value.clone().into(),
                        map_tone(p.tone),
                    )
                })
                .collect(),
        },
        SurfaceNode::Stat {
            label,
            value,
            detail,
            tone,
            ..
        } => ExtSurfaceNode::Stat {
            label: label.clone().into(),
            value: value.clone().into(),
            detail: detail.clone().map(Into::into),
            tone: map_tone(*tone),
        },
        SurfaceNode::Banner {
            title,
            text,
            tone,
            icon,
            ..
        } => ExtSurfaceNode::Banner {
            title: title.clone().map(Into::into),
            text: text.clone().into(),
            tone: map_tone(*tone),
            icon: icon.clone(),
        },
        SurfaceNode::Empty {
            id,
            title,
            detail,
            icon,
            action_label,
            action,
        } => ExtSurfaceNode::Empty {
            id: id.clone(),
            title: title.clone().into(),
            detail: detail.clone().map(Into::into),
            icon: icon.clone(),
            action_label: action_label.clone().map(Into::into),
            action: action.clone(),
        },
        SurfaceNode::Progress { label, value, .. } => ExtSurfaceNode::Progress {
            label: label.clone().map(Into::into),
            value: value.map(|v| v as f32),
        },
        SurfaceNode::List { items, .. } => ExtSurfaceNode::List {
            items: items
                .iter()
                .map(|i| SurfaceListItem {
                    id: i.id.clone(),
                    title: i.title.clone().into(),
                    subtitle: i.subtitle.clone().map(Into::into),
                    badge: i.badge.clone().map(Into::into),
                    tone: map_tone(i.tone),
                    icon: i.icon.clone(),
                    action: i.action.clone(),
                })
                .collect(),
        },
        SurfaceNode::Table { columns, rows, .. } => ExtSurfaceNode::Table {
            headers: columns.iter().map(|c| c.label.clone().into()).collect(),
            rows: rows
                .iter()
                .map(|r| {
                    (
                        r.id.clone(),
                        r.cells.iter().map(|c| c.clone().into()).collect(),
                        r.action.clone(),
                    )
                })
                .collect(),
        },
        SurfaceNode::GameGrid {
            id,
            game_keys,
            on_select,
        } => ExtSurfaceNode::GameGrid {
            id: id.clone(),
            game_keys: game_keys.clone(),
            on_select: on_select.clone(),
        },
        SurfaceNode::ExternalGrid {
            id,
            items,
            on_select,
        } => ExtSurfaceNode::ExternalGrid {
            id: id.clone(),
            items: items
                .iter()
                .map(|i| SurfaceExternalItem {
                    id: i.id.clone(),
                    title: i.title.clone().into(),
                    subtitle: i.subtitle.clone().map(Into::into),
                    image: i.image.clone(),
                    badge: i.badge.clone().map(Into::into),
                })
                .collect(),
            on_select: on_select.clone(),
        },
        SurfaceNode::Chart {
            kind,
            title,
            series,
            ..
        } => ExtSurfaceNode::Chart {
            kind: match kind {
                ChartKind::Bar => SurfaceChartKind::Bar,
                ChartKind::Line => SurfaceChartKind::Line,
                ChartKind::Donut => SurfaceChartKind::Donut,
                ChartKind::Sparkline => SurfaceChartKind::Sparkline,
            },
            title: title.clone().map(Into::into),
            series: series
                .iter()
                .map(|s| SurfaceChartSeries {
                    label: s.label.clone().into(),
                    points: s
                        .points
                        .iter()
                        .map(|(l, v)| (l.clone().into(), *v))
                        .collect(),
                    tone: map_tone(s.tone),
                })
                .collect(),
        },
        SurfaceNode::Diff { items, .. } => ExtSurfaceNode::Diff {
            items: items
                .iter()
                .map(|d| {
                    (
                        d.label.clone().into(),
                        d.before.clone().into(),
                        d.after.clone().into(),
                    )
                })
                .collect(),
        },
        other => map_control_node(other),
    }
}

fn map_control_node(node: &SurfaceNode) -> ExtSurfaceNode {
    let map_opts = |opts: &[SelectOption]| {
        opts.iter()
            .map(|o| SurfaceOption {
                value: o.value.clone(),
                label: o.label.clone().into(),
                icon: o.icon.clone(),
                tone: map_tone(o.tone),
            })
            .collect()
    };
    match node {
        SurfaceNode::TextInput {
            id,
            name,
            label,
            value,
            placeholder,
            disabled,
            on_change,
        } => ExtSurfaceNode::TextInput {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().map(Into::into),
            value: value.clone().into(),
            placeholder: placeholder.clone().map(Into::into),
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::Search {
            id,
            name,
            value,
            placeholder,
            on_submit,
            ..
        } => ExtSurfaceNode::Search {
            id: id.clone(),
            name: name.clone(),
            value: value.clone().into(),
            placeholder: placeholder.clone().map(Into::into),
            on_submit: on_submit.clone(),
        },
        SurfaceNode::Number {
            id,
            name,
            label,
            value,
            min,
            max,
            step,
            disabled,
            on_change,
        } => ExtSurfaceNode::Number {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().map(Into::into),
            value: *value,
            min: *min,
            max: *max,
            step: step.unwrap_or(1.0),
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::Switch {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        } => ExtSurfaceNode::Switch {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().into(),
            checked: *checked,
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::Select {
            id,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
        } => ExtSurfaceNode::Select {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().map(Into::into),
            value: value.clone(),
            options: map_opts(options),
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::Segmented {
            id,
            variant,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
        } => ExtSurfaceNode::Segmented {
            id: id.clone(),
            variant: match variant {
                SegmentVariant::Default => SurfaceSegmentVariant::Default,
                SegmentVariant::Compact => SurfaceSegmentVariant::Compact,
                SegmentVariant::Scale => SurfaceSegmentVariant::Scale,
            },
            name: name.clone(),
            label: label.clone().map(Into::into),
            value: value.clone(),
            options: map_opts(options),
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::Checkbox {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        } => ExtSurfaceNode::Checkbox {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().into(),
            checked: *checked,
            disabled: *disabled,
            on_change: on_change.clone(),
        },
        SurfaceNode::FolderPicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
            ..
        } => ExtSurfaceNode::FolderPicker {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().map(Into::into),
            pick_id: pick_id.clone(),
            display: display.clone().map(Into::into),
            on_pick: on_pick.clone(),
        },
        SurfaceNode::FilePicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
            ..
        } => ExtSurfaceNode::FilePicker {
            id: id.clone(),
            name: name.clone(),
            label: label.clone().map(Into::into),
            pick_id: pick_id.clone(),
            display: display.clone().map(Into::into),
            on_pick: on_pick.clone(),
        },
        SurfaceNode::Button {
            id,
            label,
            variant,
            icon,
            disabled,
            action,
            confirm,
        } => ExtSurfaceNode::Button {
            id: id.clone(),
            label: label.clone().into(),
            variant: map_btn_variant(*variant),
            icon: icon.clone(),
            disabled: *disabled,
            action: action.clone(),
            confirm: confirm.clone().map(Into::into),
        },
        SurfaceNode::Link {
            id,
            label,
            url,
            icon,
        } => ExtSurfaceNode::Link {
            id: id.clone(),
            label: label.clone().into(),
            url: url.clone(),
            icon: icon.clone(),
        },
        SurfaceNode::Unsupported { raw_type, .. } => ExtSurfaceNode::Unsupported {
            raw_type: raw_type.clone().into(),
        },
        _ => ExtSurfaceNode::Divider,
    }
}

/// Convert a validated [`ExtSurface`] into a UI-kit [`ExtSurfaceSpec`].
pub fn surface_to_ui_spec(surface: &ExtSurface) -> ExtSurfaceSpec {
    match surface {
        ExtSurface::Page {
            title,
            max_width,
            body,
        } => ExtSurfaceSpec::Page {
            title: title.clone().into(),
            max_width_px: *max_width,
            body: body.iter().map(surface_node_to_ui).collect(),
        },
        ExtSurface::Widget { body, actions } => ExtSurfaceSpec::Widget {
            body: body.iter().map(surface_node_to_ui).collect(),
            actions: actions.iter().map(surface_node_to_ui).collect(),
        },
        ExtSurface::Dialog {
            title,
            body,
            footer,
            ..
        } => ExtSurfaceSpec::Dialog {
            title: title.clone().into(),
            body: body.iter().map(surface_node_to_ui).collect(),
            footer: footer.iter().map(surface_node_to_ui).collect(),
        },
        ExtSurface::Wizard {
            title,
            steps,
            current_step,
        } => {
            let step = steps.get(*current_step).or_else(|| steps.first());
            ExtSurfaceSpec::Wizard {
                title: title.clone().into(),
                step_index: *current_step,
                step_count: steps.len(),
                step_title: step.map(|s| s.title.clone().into()).unwrap_or_default(),
                body: step
                    .map(|s| s.body.iter().map(surface_node_to_ui).collect())
                    .unwrap_or_default(),
                footer: step
                    .map(|s| s.footer.iter().map(surface_node_to_ui).collect())
                    .unwrap_or_default(),
            }
        }
        ExtSurface::Sheet { title, body } => ExtSurfaceSpec::Sheet {
            title: title.clone().into(),
            body: body.iter().map(surface_node_to_ui).collect(),
        },
        ExtSurface::Overlay {
            body,
            dismissible,
            on_dismiss,
        } => ExtSurfaceSpec::Overlay {
            body: body.iter().map(surface_node_to_ui).collect(),
            dismissible: *dismissible,
            on_dismiss: on_dismiss.clone(),
        },
    }
}
