//! Signed Community Addons Catalog browser and `Stores & Accounts > Addons` hub.

use std::rc::Rc;

use gpui_kit::{App, Window};
use irori_ui::hooks::{CacheableTabHandle, PackApplyCallbacks};

/// Build the Extensions & Catalog tab embedded in `Stores & Accounts`.
pub fn extensions_manage_tab_handle(
    _pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> CacheableTabHandle {
    CacheableTabHandle {
        view: crate::addons_view(window, cx),
        clear_image_cache: Rc::new(|_, _| {}),
        render_hub_actions: Rc::new(|_, _| Vec::new()),
    }
}
