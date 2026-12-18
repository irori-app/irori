use std::path::Path;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollDelta, ScrollWheelEvent, Styled as _, TestAppContext,
    VisualTestContext, Window, WindowBounds, WindowOptions, div, point, px, size,
};

use super::max_h_scroll;

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
}

fn scroll_down(vcx: &mut VisualTestContext, viewport_selector: &'static str, steps: usize) {
    for _ in 0..steps {
        let vp = vcx
            .debug_bounds(viewport_selector)
            .expect("viewport must render");
        vcx.simulate_event(ScrollWheelEvent {
            position: vp.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            ..Default::default()
        });
        draw(vcx);
    }
}

fn row_items(count: usize) -> Vec<Div> {
    (0..count)
        .map(|ix| {
            let is_last = ix + 1 == count;
            div()
                .w_full()
                .h(px(40.))
                .flex_shrink_0()
                .when(is_last, |d| d.debug_selector(|| "scroll-last-row".into()))
        })
        .collect()
}

struct ColumnCase {
    rows: usize,
}

impl Render for ColumnCase {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(300.))
            .child(div().h(px(24.)).flex_shrink_0())
            .child(
                max_h_scroll(
                    "col-scroll",
                    px(120.),
                    v_flex().w_full().children(row_items(self.rows)),
                )
                .debug_selector(|| "col-viewport".into()),
            )
            .child(
                div()
                    .h(px(24.))
                    .flex_shrink_0()
                    .debug_selector(|| "col-footer".into()),
            )
    }
}

struct RowFlexCase;

impl Render for RowFlexCase {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w(px(500.))
            .items_start()
            .gap_4()
            .child(
                max_h_scroll(
                    "row-scroll",
                    px(120.),
                    v_flex().w_full().children(row_items(12)),
                )
                .flex_1()
                .min_w_0()
                .debug_selector(|| "row-viewport".into()),
            )
            .child(
                div()
                    .w(px(160.))
                    .h(px(120.))
                    .flex_shrink_0()
                    .debug_selector(|| "row-sibling".into()),
            )
    }
}

struct NestedInScrollDialogCase;

impl Render for NestedInScrollDialogCase {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            v_flex().size_full().overflow_y_scrollbar().child(
                v_flex()
                    .w(px(400.))
                    .gap_2()
                    .child(div().h(px(32.)).flex_shrink_0())
                    .child(
                        max_h_scroll(
                            "nested-scroll",
                            px(120.),
                            v_flex().w_full().children(row_items(12)),
                        )
                        .debug_selector(|| "nested-viewport".into()),
                    )
                    .child(
                        div()
                            .h(px(32.))
                            .flex_shrink_0()
                            .debug_selector(|| "nested-footer".into()),
                    ),
            ),
        )
    }
}

fn open<V: Render + 'static>(
    cx: &mut TestAppContext,
    build: impl FnOnce() -> V + 'static,
) -> VisualTestContext {
    cx.update(gpui_kit::init);
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(800.), px(600.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| build())).expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    vcx
}

#[gpui_kit::test]
fn max_h_scroll_scrolls_long_list_and_fits_short_list(cx: &mut TestAppContext) {
    let mut vcx = open(cx, || ColumnCase { rows: 12 });
    let vp = vcx.debug_bounds("col-viewport").unwrap();
    let last_before = vcx.debug_bounds("scroll-last-row").unwrap();
    assert!((vp.size.height - px(120.)).abs() <= px(1.), "{vp:?}");
    assert!(
        last_before.bottom() > vp.bottom(),
        "{last_before:?} vs {vp:?}"
    );

    scroll_down(&mut vcx, "col-viewport", 10);
    let vp = vcx.debug_bounds("col-viewport").unwrap();
    let last_after = vcx.debug_bounds("scroll-last-row").unwrap();
    assert!(
        last_after.bottom() <= vp.bottom() + px(1.) && last_after.top() >= vp.top(),
        "last row did not scroll into view: {last_after:?} vs {vp:?}"
    );

    let mut short_vcx = open(cx, || ColumnCase { rows: 2 });
    let short_vp = short_vcx.debug_bounds("col-viewport").unwrap();
    assert!(
        (short_vp.size.height - px(80.)).abs() <= px(1.),
        "short list should fit its 2x40px rows without empty space: {short_vp:?}"
    );
}

#[gpui_kit::test]
fn max_h_scroll_works_inside_flex_row_and_nested_scroll(cx: &mut TestAppContext) {
    let mut row_vcx = open(cx, || RowFlexCase);
    let vp = row_vcx.debug_bounds("row-viewport").unwrap();
    let sib = row_vcx.debug_bounds("row-sibling").unwrap();
    assert!((vp.size.height - px(120.)).abs() <= px(1.), "{vp:?}");
    assert!(
        vp.right() <= sib.left() + px(1.),
        "flex_1 scroll viewport must share row width with sibling: {vp:?} vs {sib:?}"
    );
    scroll_down(&mut row_vcx, "row-viewport", 10);
    let vp = row_vcx.debug_bounds("row-viewport").unwrap();
    let last = row_vcx.debug_bounds("scroll-last-row").unwrap();
    assert!(
        last.bottom() <= vp.bottom() + px(1.) && last.top() >= vp.top(),
        "row flex list did not scroll to last row: {last:?} vs {vp:?}"
    );

    let mut nested_vcx = open(cx, || NestedInScrollDialogCase);
    let vp = nested_vcx.debug_bounds("nested-viewport").unwrap();
    assert!((vp.size.height - px(120.)).abs() <= px(1.), "{vp:?}");
    scroll_down(&mut nested_vcx, "nested-viewport", 10);
    let vp = nested_vcx.debug_bounds("nested-viewport").unwrap();
    let last = nested_vcx.debug_bounds("scroll-last-row").unwrap();
    assert!(
        last.bottom() <= vp.bottom() + px(1.) && last.top() >= vp.top(),
        "nested dialog list did not scroll to last row: {last:?} vs {vp:?}"
    );
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name.starts_with("gpui-pre") || name.starts_with("gilrs") {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
            && !name.ends_with("tests.rs")
        {
            out.push(path);
        }
    }
}

#[test]
fn no_max_size_on_overflow_scrollbar_elements() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates directory");
    let mut files = Vec::new();
    collect_rs_files(crates_dir, &mut files);
    files.sort();

    let mut violations = Vec::new();
    for path in files {
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = src.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            let axis = if line.contains(".overflow_y_scrollbar(") {
                Some("y")
            } else if line.contains(".overflow_x_scrollbar(") {
                Some("x")
            } else if line.contains(".overflow_scrollbar(") {
                Some("both")
            } else {
                None
            };
            let Some(axis) = axis else {
                continue;
            };

            let mut chain: Vec<(usize, &str)> = Vec::new();
            for j in (i.saturating_sub(25)..=i).rev() {
                let l = lines[j];
                let st = l.trim();
                if j < i && (st.ends_with(".child(") || st.ends_with(".children(")) {
                    break;
                }
                if j == i && (st.contains(".child(") || st.contains(".children(")) {
                    chain.push((j + 1, l));
                    break;
                }
                chain.push((j + 1, l));
                if st.contains("div(")
                    || st.contains("v_flex(")
                    || st.contains("h_flex(")
                    || st.contains("surface_inset(")
                    || st.starts_with("let ")
                    || st.starts_with("return ")
                    || st.starts_with("base.")
                {
                    break;
                }
            }
            for (j, &l) in lines
                .iter()
                .enumerate()
                .take(lines.len().min(i + 15))
                .skip(i + 1)
            {
                let st = l.trim();
                if st.contains(".child(")
                    || st.contains(".children(")
                    || st.contains(".into_any_element(")
                    || matches!(st, ")" | ")," | "};" | "}")
                {
                    break;
                }
                chain.push((j + 1, l));
            }

            let bad = chain.iter().any(|(_, l)| {
                let st = l.trim_start();
                if st.starts_with("//") || l.contains(".child(") || l.contains(".children(") {
                    return false;
                }
                let has_max_h = l.contains(".max_h(") || l.contains(".max_h_");
                let has_max_w = l.contains(".max_w(") || l.contains(".max_w_");
                match axis {
                    "y" => has_max_h,
                    "x" => has_max_w,
                    _ => has_max_h || has_max_w,
                }
            });
            if bad {
                let rel = path.strip_prefix(crates_dir).unwrap_or(&path);
                violations.push(format!("{}:{}", rel.display(), i + 1));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "gpui-component 0.8.0 Scrollable retains max_size on its inner content and breaks scrolling. Use irori_ui::style::max_h_scroll instead at:\n  {}",
        violations.join("\n  ")
    );
}
