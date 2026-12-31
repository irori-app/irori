#![cfg(unix)]

use super::*;
use gpui_kit::AppContext as _;
use std::sync::OnceLock;

fn test_backend() -> irori_services::Backend {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = tempfile::tempdir().expect("temp dir").keep();
        irori_core::Paths::init(irori_core::Paths::under(&root));
        root
    });
    let b = irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend");
    irori_services_prefixes::register(&b);
    b
}

#[gpui_kit::test]
fn prefix_detail_filters_file_symlinks_and_virtualizes_large_link_lists(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = test_backend();
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix_path = dir.path().join("wine-pfx");
    let host_dll = dir.path().join("host-wine/kernel32.dll");
    std::fs::create_dir_all(prefix_path.join("drive_c/windows/system32")).expect("system32");
    std::fs::create_dir_all(prefix_path.join("drive_c/Mods")).expect("mods");
    std::fs::create_dir_all(host_dll.parent().expect("parent")).expect("host wine");
    std::fs::write(&host_dll, b"dll").expect("dll");
    std::fs::write(
        prefix_path.join("system.reg"),
        "WINE REGISTRY Version 2\n#arch=win64\n",
    )
    .expect("system.reg");

    for i in 0..100 {
        std::os::unix::fs::symlink(
            &host_dll,
            prefix_path.join(format!("drive_c/windows/system32/lib{i:03}.dll")),
        )
        .expect("dll symlink");
    }
    for i in 0..20 {
        let target = dir.path().join(format!("host-mods/pack-{i:02}"));
        std::fs::create_dir_all(&target).expect("host mod dir");
        std::os::unix::fs::symlink(
            &target,
            prefix_path.join(format!("drive_c/Mods/pack-{i:02}")),
        )
        .expect("dir symlink");
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
        crate::i18n::register();
    });
    let (handle, view) = cx.update(|cx| {
        let opts = gpui_kit::WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                gpui_kit::Bounds::centered(
                    None,
                    gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)),
                    cx,
                ),
            )),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, move |w, cx| {
            cx.new(|cx| PrefixDetailView::new(prefix_path, w, cx))
        })
        .expect("open prefix detail window")
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(handle, cx);
    for _ in 0..200 {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.activate_window();
            w.refresh();
            let _ = w.draw(cx);
        });
        if vcx.read(|cx| view.read(cx).detail.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    vcx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    });

    let (link_count, sizes_len) = vcx.read(|cx| {
        let v = view.read(cx);
        (
            v.detail.as_ref().map_or(0, |d| d.linked_folders.len()),
            v.link_sizes.len(),
        )
    });
    assert_eq!(
        link_count, 20,
        "100 symlinked DLLs must be filtered out while all 20 external folders remain"
    );
    assert_eq!(
        sizes_len, 20,
        "lists above INLINE_LINKS_LIMIT must populate virtual list row sizes"
    );
}
