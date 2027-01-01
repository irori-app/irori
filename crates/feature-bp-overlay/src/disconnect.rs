//! A second activation must target the same Bluetooth device in the same drawer.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct DisconnectGuard(Option<(String, Instant)>);

impl DisconnectGuard {
    pub(crate) fn is_armed(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    pub(crate) fn request(&mut self, address: &str) -> bool {
        if self.pending(address) {
            self.clear();
            return true;
        }
        self.0 = Some((address.to_owned(), Instant::now()));
        false
    }

    fn pending(&self, address: &str) -> bool {
        self.0.as_ref().is_some_and(|(target, start)| {
            target == address && start.elapsed() < Duration::from_secs(6)
        })
    }

    pub(crate) fn label(&self, address: &str, name: &str) -> gpui_kit::SharedString {
        let key = if self.pending(address) {
            "bigpicture.quick.disconnect_confirm"
        } else {
            "bigpicture.quick.disconnect_controller"
        };
        irori_ui::i18n::t_args(key, &[("name", name)])
    }
}

#[test]
fn confirmation_is_scoped_to_one_device_and_expires() {
    let mut guard = DisconnectGuard::default();
    assert!(!guard.request("first"));
    assert!(!guard.request("second"));
    assert!(guard.request("second"));
    assert!(!guard.request("second"));
    guard.clear();
    assert!(!guard.request("second"));
    guard.0 = Some(("second".into(), Instant::now() - Duration::from_secs(7)));
    assert!(!guard.request("second"));
}
