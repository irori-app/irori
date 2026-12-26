//! Read the system mixer once on audio-tab entry and after output changes.
//! Ignore late replies from the old output. A missing read never becomes 100%.

use gpui_kit::Context;
use irori_services::audio::{self, Change, Volume, VolumeTarget};
use irori_ui_bigpicture::hooks::BpHostSnapshot;

use super::QuickAccessDrawer;

#[derive(Default)]
pub(super) struct SystemVolume {
    pub(super) output: Option<String>,
    pub(super) value: Option<Volume>,
    pub(super) busy: bool,
    generation: u64,
}

impl SystemVolume {
    pub(super) fn invalidate(&mut self) {
        self.output = None;
        self.value = None;
        self.busy = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

fn current_output(snap: &BpHostSnapshot) -> Option<&str> {
    snap.outputs
        .iter()
        .find(|o| o.current)
        .map(|o| o.id.as_str())
}

impl QuickAccessDrawer {
    pub(super) fn refresh_volume(&mut self, snap: &BpHostSnapshot, cx: &mut Context<Self>) {
        if snap.switching_output {
            return;
        }
        let output = current_output(snap);
        if self.volume.output.as_deref() != output {
            self.volume.invalidate();
            self.volume.output = output.map(str::to_owned);
            if output.is_some() {
                self.request_volume(None, cx);
            }
        }
    }

    pub(super) fn change_volume(
        &mut self,
        snap: &BpHostSnapshot,
        change: Change,
        cx: &mut Context<Self>,
    ) {
        if self.volume.busy || snap.switching_output {
            return;
        }
        if self.volume.output.as_deref() != current_output(snap) || self.volume.value.is_none() {
            self.host.refresh_outputs(cx);
            self.volume.invalidate();
            self.refresh_volume(snap, cx);
        } else {
            self.request_volume(Some(change), cx);
        }
    }

    fn request_volume(&mut self, change: Option<Change>, cx: &mut Context<Self>) {
        if cx.is_test() {
            return;
        }
        let Some(output) = self.volume.output.clone() else {
            return;
        };
        let generation = self.volume.generation;
        self.volume.busy = true;
        let writing = change.is_some();
        let task = irori_ui::run(cx, async move {
            if let Some(change) = change {
                let outputs = audio::outputs().await?;
                if !outputs.iter().any(|o| o.current && o.id == output) {
                    return Ok(None);
                }
                audio::change(None, VolumeTarget::System, change).await?;
            }
            Ok(audio::audio(None).await?.system)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|err| {
                tracing::warn!("Quick Access mixer unavailable: {err:#}");
                None
            });
            if let Err(err) = this.update(cx, |this, cx| {
                if this.volume.generation == generation {
                    this.volume.busy = false;
                    this.volume.value = result;
                    if result.is_none() && writing {
                        this.host.refresh_outputs(cx);
                    }
                    this.host.notify(cx);
                    cx.notify();
                }
            }) {
                tracing::debug!(?err, "audio drawer closed");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AppContext as _;
    use irori_services::audio::AudioOutput;
    use irori_ui_bigpicture::hooks::BpHost;

    #[gpui_kit::test]
    fn changing_or_losing_audio_output_invalidates_the_previous_read(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let drawer = cx.new(|_| QuickAccessDrawer::new(BpHost::noop()));
        drawer.update(cx, |d, cx| {
            let mut snap = BpHostSnapshot::default();
            snap.outputs.push(AudioOutput {
                id: "speaker".into(),
                name: "speaker".into(),
                current: true,
            });
            d.refresh_volume(&snap, cx);
            let first_read = d.volume.generation;
            d.volume.value = Some(Volume {
                percent: 45,
                muted: false,
            });
            d.refresh_volume(&snap, cx);
            assert_eq!(d.volume.value.map(|v| v.percent), Some(45));
            snap.outputs.first_mut().unwrap().id = "headset".into();
            d.refresh_volume(&snap, cx);
            assert!(d.volume.value.is_none());
            assert_ne!(first_read, d.volume.generation);
            d.volume.value = Some(Volume {
                percent: 65,
                muted: true,
            });
            snap.outputs.clear();
            d.refresh_volume(&snap, cx);
            assert!(d.volume.value.is_none());
            assert!(d.volume.output.is_none());
        });
    }
}
