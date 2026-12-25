use gpui_kit::{Context, RenderImage as Img, Task};
pub use irori_packs::animated_backdrop::{BackdropOwner, BackdropPauseReason};
use std::sync::Arc;
pub struct AnimatedBackdropPlayer(pub BackdropOwner, pub Option<Arc<Img>>, Option<Task<()>>);
impl AnimatedBackdropPlayer {
    pub fn new(owner: BackdropOwner, cx: &mut Context<Self>) -> Self {
        let mut p = Self(owner, None, None);
        let rm = cx.has_global::<crate::Models>() && crate::style::reduce_motion(cx);
        p.set_paused(BackdropPauseReason::ReducedMotion, rm, cx);
        p
    }
    pub fn set_paused(&mut self, r: BackdropPauseReason, off: bool, cx: &mut Context<Self>) {
        if off {
            self.0.pause_and_cancel(r, &mut self.2);
            self.swap(None, cx);
        } else if let Some(s) = self.0.resume_session(r, self.2.is_none()) {
            self.2 = Some(cx.spawn(async move |this, cx| {
                while let Some((i, d)) = cx.background_executor().spawn(s.step_future()).await
                    && let Some(d) = this.update(cx, |p, cx| p.swap(Some(i), cx)).ok().and(d)
                {
                    cx.background_executor().timer(d).await;
                }
                drop(this.update(cx, |p, _| p.2 = None));
            }));
        }
    }
    fn swap(&mut self, i: Option<image::Frame>, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.1, i.map(|i| Arc::new(Img::new(vec![i]))));
        old.into_iter().for_each(|o| cx.drop_image(o, None));
        cx.notify();
    }
}
#[cfg(test)]
#[path = "animated_backdrop_tests.rs"]
mod tests;
