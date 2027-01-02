//! Leaf item and interactive-control parsers for unified declarative surfaces.

use anyhow::{Result, ensure};
use serde_json::{Map, Value};

use super::super::{
    BackgroundFit, BackgroundImage, ChartSeries, DiffItem, ExternalGridItem, KvPair,
    LayoutDirection, LayoutStyle, ListItem, MAX_SURFACE_TEXT_CHARS, MAX_TITLE_CHARS, SelectOption,
    SurfaceGap, SurfaceNode, TableColumn, TableRow, is_valid_image_src, sanitize_clean_text,
};
use super::{
    MAX_URL_CHARS, bounded_u16, field_any, opt_choice, opt_flag, opt_icon, opt_ident_any, opt_text,
    req_ident, req_text,
};
use anyhow::bail;
use serde::Deserialize as _;

pub(super) fn parse_background_image(
    obj: &Map<String, Value>,
    allowed_hosts: &[String],
) -> Result<Option<BackgroundImage>> {
    let (src, options) = match field_any(obj, "backgroundImage", "background_image") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => (
            sanitize_clean_text("backgroundImage", s, MAX_URL_CHARS, false)?,
            None,
        ),
        Some(Value::Object(o)) => (req_text(o, "src", MAX_URL_CHARS, false)?, Some(o)),
        Some(_) => bail!("backgroundImage must be a string or object with src"),
    };
    ensure!(
        is_valid_image_src(&src, allowed_hosts),
        "backgroundImage src `{src}` is not allowed"
    );
    let frac = |camel: &str, snake: &str, default: f32| -> Result<f32> {
        match options.and_then(|o| field_any(o, camel, snake)) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
                .map(|n| n as f32)
                .ok_or_else(|| anyhow::anyhow!("backgroundImage.{camel} must be in 0..=1")),
        }
    };
    let fit: BackgroundFit = match options.and_then(|o| o.get("fit")) {
        None | Some(Value::Null) => BackgroundFit::Cover,
        Some(v @ Value::String(_)) => BackgroundFit::deserialize(v)
            .map_err(|_| anyhow::anyhow!("invalid backgroundImage.fit"))?,
        Some(_) => bail!("backgroundImage.fit must be a string"),
    };
    Ok(Some(BackgroundImage {
        src,
        fit,
        opacity: frac("opacity", "opacity", 0.25)?,
        position_x: frac("positionX", "position_x", 0.5)?,
        position_y: frac("positionY", "position_y", 0.5)?,
    }))
}

pub(super) fn parse_layout_style(obj: &Map<String, Value>) -> Result<LayoutStyle> {
    let gap = match obj.get("gap") {
        Some(v) if v.is_number() => {
            bounded_u16(obj, "gap", "gap", 0, 64)?.unwrap_or(SurfaceGap::Normal.pixels())
        }
        _ => opt_choice::<SurfaceGap>(obj, "gap")?.pixels(),
    };
    let direction: LayoutDirection = opt_choice(obj, "direction")?;
    let min_item_width = bounded_u16(obj, "minItemWidth", "min_item_width", 32, 2048)?;
    let wrap = opt_flag(obj, "wrap", min_item_width.is_some())?;
    ensure!(
        min_item_width.is_none() || wrap,
        "layout minItemWidth requires wrap: true"
    );
    ensure!(
        !wrap || direction == LayoutDirection::Row,
        "layout wrap requires direction \"row\""
    );
    Ok(LayoutStyle {
        direction,
        align: opt_choice(obj, "align")?,
        justify: opt_choice(obj, "justify")?,
        wrap,
        min_item_width,
        gap,
        padding: bounded_u16(obj, "padding", "padding", 0, 96)?.unwrap_or(0),
        max_width: bounded_u16(obj, "maxWidth", "max_width", 32, 4096)?,
        min_height: bounded_u16(obj, "minHeight", "min_height", 0, 1024)?,
        grow: bounded_u16(obj, "grow", "grow", 0, 12)?.unwrap_or(0),
        basis: bounded_u16(obj, "basis", "basis", 0, 2048)?,
        background: opt_choice(obj, "background")?,
        border: opt_flag(obj, "border", false)?,
        radius: bounded_u16(obj, "radius", "radius", 0, 64)?,
    })
}

pub(super) fn parse_input_or_action_node(
    ty: &str,
    id: String,
    obj: &Map<String, Value>,
) -> Result<SurfaceNode> {
    let node = match ty {
        "textInput" | "text_input" => SurfaceNode::TextInput {
            id,
            name: req_ident(obj, "name")?,
            label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
            value: sanitize_clean_text(
                "textInput.value",
                obj.get("value").and_then(Value::as_str).unwrap_or_default(),
                MAX_SURFACE_TEXT_CHARS,
                false,
            )?,
            placeholder: opt_text(obj, "placeholder", "placeholder", MAX_TITLE_CHARS, false)?,
            disabled: opt_flag(obj, "disabled", false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
        },
        "search" => SurfaceNode::Search {
            id,
            name: req_ident(obj, "name")?,
            value: sanitize_clean_text(
                "search.value",
                obj.get("value").and_then(Value::as_str).unwrap_or_default(),
                256,
                false,
            )?,
            placeholder: opt_text(obj, "placeholder", "placeholder", MAX_TITLE_CHARS, false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
            on_submit: opt_ident_any(obj, "onSubmit", "on_submit")?,
        },
        "number" => {
            let value = obj
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .ok_or_else(|| anyhow::anyhow!("number node requires finite `value`"))?;
            SurfaceNode::Number {
                id,
                name: req_ident(obj, "name")?,
                label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
                value,
                min: obj
                    .get("min")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite()),
                max: obj
                    .get("max")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite()),
                step: obj
                    .get("step")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0),
                disabled: opt_flag(obj, "disabled", false)?,
                on_change: opt_ident_any(obj, "onChange", "on_change")?,
            }
        }
        "switch" => SurfaceNode::Switch {
            id,
            name: req_ident(obj, "name")?,
            label: req_text(obj, "label", MAX_TITLE_CHARS, false)?,
            checked: opt_flag(obj, "checked", false)?,
            disabled: opt_flag(obj, "disabled", false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
        },
        "select" => SurfaceNode::Select {
            id,
            name: req_ident(obj, "name")?,
            label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
            value: opt_text(obj, "value", "value", MAX_TITLE_CHARS, false)?,
            options: parse_select_options(obj)?,
            disabled: opt_flag(obj, "disabled", false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
        },
        "segmented" => SurfaceNode::Segmented {
            id,
            variant: opt_choice(obj, "variant")?,
            name: req_ident(obj, "name")?,
            label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
            value: opt_text(obj, "value", "value", MAX_TITLE_CHARS, false)?,
            options: parse_select_options(obj)?,
            disabled: opt_flag(obj, "disabled", false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
        },
        "checkbox" => SurfaceNode::Checkbox {
            id,
            name: req_ident(obj, "name")?,
            label: req_text(obj, "label", MAX_TITLE_CHARS, false)?,
            checked: opt_flag(obj, "checked", false)?,
            disabled: opt_flag(obj, "disabled", false)?,
            on_change: opt_ident_any(obj, "onChange", "on_change")?,
        },
        "folderPicker" | "folder_picker" => SurfaceNode::FolderPicker {
            id,
            name: req_ident(obj, "name")?,
            label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
            pick_id: opt_ident_any(obj, "pickId", "pick_id")?
                .ok_or_else(|| anyhow::anyhow!("folderPicker requires `pickId`"))?,
            handle_id: opt_ident_any(obj, "handleId", "handle_id")?,
            display: opt_text(obj, "display", "display", MAX_TITLE_CHARS, false)?,
            on_pick: opt_ident_any(obj, "onPick", "on_pick")?,
        },
        "filePicker" | "file_picker" => {
            let filters: Vec<String> = obj
                .get("filters")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .take(16)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            SurfaceNode::FilePicker {
                id,
                name: req_ident(obj, "name")?,
                label: opt_text(obj, "label", "label", MAX_TITLE_CHARS, false)?,
                pick_id: opt_ident_any(obj, "pickId", "pick_id")?
                    .ok_or_else(|| anyhow::anyhow!("filePicker requires `pickId`"))?,
                handle_id: opt_ident_any(obj, "handleId", "handle_id")?,
                display: opt_text(obj, "display", "display", MAX_TITLE_CHARS, false)?,
                filters,
                on_pick: opt_ident_any(obj, "onPick", "on_pick")?,
            }
        }
        "button" => SurfaceNode::Button {
            id,
            label: req_text(obj, "label", MAX_TITLE_CHARS, false)?,
            variant: opt_choice(obj, "variant")?,
            icon: opt_icon(obj)?,
            disabled: opt_flag(obj, "disabled", false)?,
            action: req_ident(obj, "action")?,
            confirm: opt_text(obj, "confirm", "confirm", MAX_SURFACE_TEXT_CHARS, false)?,
        },
        "link" => {
            let url = req_text(
                obj,
                if obj.contains_key("url") {
                    "url"
                } else {
                    "href"
                },
                MAX_URL_CHARS,
                false,
            )?;
            crate::ui_slot::validate_https_href(&url)?;
            SurfaceNode::Link {
                id,
                label: req_text(obj, "label", MAX_TITLE_CHARS, false)?,
                url,
                icon: opt_icon(obj)?,
            }
        }
        unknown => SurfaceNode::Unsupported {
            id,
            raw_type: unknown
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect(),
        },
    };
    Ok(node)
}

pub(super) fn parse_kv_items(obj: &Map<String, Value>) -> Result<Vec<KvPair>> {
    let arr = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("kv requires `items` array"))?;
    ensure!(arr.len() <= 64, "kv exceeds 64 items");
    arr.iter()
        .map(|it| {
            let o = it
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("kv item must be an object"))?;
            Ok(KvPair {
                label: req_text(o, "label", MAX_TITLE_CHARS, false)?,
                value: sanitize_clean_text(
                    "kv.value",
                    o.get("value").and_then(Value::as_str).unwrap_or_default(),
                    MAX_SURFACE_TEXT_CHARS,
                    false,
                )?,
                tone: opt_choice(o, "tone")?,
            })
        })
        .collect()
}

pub(super) fn parse_list_items(obj: &Map<String, Value>) -> Result<Vec<ListItem>> {
    let arr = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("list requires `items` array"))?;
    ensure!(arr.len() <= 500, "list exceeds 500 items");
    arr.iter()
        .map(|it| {
            let o = it
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("list item must be an object"))?;
            Ok(ListItem {
                id: req_ident(o, "id")?,
                title: req_text(o, "title", MAX_TITLE_CHARS, false)?,
                subtitle: opt_text(o, "subtitle", "subtitle", MAX_TITLE_CHARS, false)?,
                badge: opt_text(o, "badge", "badge", MAX_TITLE_CHARS, false)?,
                tone: opt_choice(o, "tone")?,
                icon: opt_icon(o)?,
                action: opt_ident_any(o, "action", "action")?,
            })
        })
        .collect()
}

pub(super) fn parse_table(obj: &Map<String, Value>) -> Result<(Vec<TableColumn>, Vec<TableRow>)> {
    let cols_raw = obj
        .get("columns")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("table requires `columns` array"))?;
    ensure!(
        (1..=12).contains(&cols_raw.len()),
        "table requires 1..=12 columns"
    );
    let columns: Vec<TableColumn> = cols_raw
        .iter()
        .map(|c| {
            let o = c
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("table column must be object"))?;
            Ok(TableColumn {
                key: req_ident(o, "key")?,
                label: req_text(o, "label", MAX_TITLE_CHARS, false)?,
            })
        })
        .collect::<Result<_>>()?;
    let rows_raw = obj
        .get("rows")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    ensure!(rows_raw.len() <= 500, "table exceeds 500 rows");
    let rows: Vec<TableRow> = rows_raw
        .iter()
        .map(|r| {
            let o = r
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("table row must be object"))?;
            let cells_raw = o
                .get("cells")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("table row requires `cells`"))?;
            ensure!(
                cells_raw.len() == columns.len(),
                "table row cell count mismatch"
            );
            let cells = cells_raw
                .iter()
                .map(|c| {
                    sanitize_clean_text(
                        "table.cell",
                        c.as_str().unwrap_or_default(),
                        MAX_TITLE_CHARS,
                        false,
                    )
                })
                .collect::<Result<_>>()?;
            Ok(TableRow {
                id: req_ident(o, "id")?,
                cells,
                action: opt_ident_any(o, "action", "action")?,
            })
        })
        .collect::<Result<_>>()?;
    Ok((columns, rows))
}

pub(super) fn parse_external_grid(
    obj: &Map<String, Value>,
    allowed_hosts: &[String],
) -> Result<Vec<ExternalGridItem>> {
    let arr = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("externalGrid requires `items` array"))?;
    ensure!(arr.len() <= 200, "externalGrid exceeds 200 items");
    arr.iter()
        .map(|it| {
            let o = it
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("externalGrid item must be an object"))?;
            let image = opt_text(o, "image", "image", MAX_URL_CHARS, false)?;
            if let Some(src) = &image {
                ensure!(
                    is_valid_image_src(src, allowed_hosts),
                    "externalGrid image `{src}` is not allowed"
                );
            }
            Ok(ExternalGridItem {
                id: req_ident(o, "id")?,
                title: req_text(o, "title", MAX_TITLE_CHARS, false)?,
                subtitle: opt_text(o, "subtitle", "subtitle", MAX_TITLE_CHARS, false)?,
                image,
                badge: opt_text(o, "badge", "badge", MAX_TITLE_CHARS, false)?,
            })
        })
        .collect()
}

pub(super) fn parse_chart_series(obj: &Map<String, Value>) -> Result<Vec<ChartSeries>> {
    let arr = obj
        .get("series")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("chart requires `series` array"))?;
    ensure!(
        !arr.is_empty() && arr.len() <= 8,
        "chart requires 1..=8 series"
    );
    arr.iter()
        .map(|s| {
            let o = s
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("chart series must be object"))?;
            let pts = o
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("chart series requires `points`"))?;
            ensure!(pts.len() <= 128, "chart series exceeds 128 points");
            let mut points = Vec::with_capacity(pts.len());
            for p in pts {
                let pair = p
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or_else(|| anyhow::anyhow!("chart point must be [label, number]"))?;
                let lbl = sanitize_clean_text(
                    "chart.point",
                    pair[0].as_str().unwrap_or_default(),
                    64,
                    false,
                )?;
                let val = pair[1]
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| anyhow::anyhow!("chart point value must be finite"))?;
                points.push((lbl, val));
            }
            Ok(ChartSeries {
                label: req_text(o, "label", MAX_TITLE_CHARS, false)?,
                points,
                tone: opt_choice(o, "tone")?,
            })
        })
        .collect()
}

pub(super) fn parse_diff_items(obj: &Map<String, Value>) -> Result<Vec<DiffItem>> {
    let arr = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("diff requires `items` array"))?;
    ensure!(arr.len() <= 200, "diff exceeds 200 items");
    arr.iter()
        .map(|it| {
            let o = it
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("diff item must be object"))?;
            Ok(DiffItem {
                label: req_text(o, "label", MAX_TITLE_CHARS, false)?,
                before: sanitize_clean_text(
                    "diff.before",
                    o.get("before").and_then(Value::as_str).unwrap_or_default(),
                    MAX_SURFACE_TEXT_CHARS,
                    false,
                )?,
                after: sanitize_clean_text(
                    "diff.after",
                    o.get("after").and_then(Value::as_str).unwrap_or_default(),
                    MAX_SURFACE_TEXT_CHARS,
                    false,
                )?,
            })
        })
        .collect()
}

pub(super) fn parse_select_options(obj: &Map<String, Value>) -> Result<Vec<SelectOption>> {
    let arr = obj
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("select/segmented requires `options` array"))?;
    ensure!(
        !arr.is_empty() && arr.len() <= 100,
        "options must contain 1..=100 items"
    );
    arr.iter()
        .map(|it| {
            let o = it
                .as_object()
                .ok_or_else(|| anyhow::anyhow!("option must be object"))?;
            Ok(SelectOption {
                value: req_text(o, "value", MAX_TITLE_CHARS, false)?,
                label: req_text(o, "label", MAX_TITLE_CHARS, false)?,
                icon: opt_icon(o)?,
                tone: opt_choice(o, "tone")?,
            })
        })
        .collect()
}
