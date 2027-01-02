//! Audio device selection uses the backend's device IDs and reads the system
//! selection back. Never substitute the system mixer for a missing game stream.

use gpui_kit::{App, Context, SharedString};
use irori_services::audio::{AudioOutput, VolumeTarget};
use irori_ui::i18n::t;
use irori_ui::models;

use super::state::SectionHeader;
use super::{DrawerItem, DrawerPane, DrawerRow, DrawerTab, OverlayDrawerView};

#[derive(Default)]
pub(super) struct DeviceState {
    inputs: Vec<AudioOutput>,
    generation: u64,
    writing: bool,
}

fn selected(devices: &[AudioOutput]) -> Option<&AudioOutput> {
    devices.iter().find(|out| out.current)
}

fn same_input(inputs: &[AudioOutput], expected: Option<&str>) -> bool {
    expected.is_some_and(|id| selected(inputs).is_some_and(|input| input.id == id))
}

impl OverlayDrawerView {
    pub(super) fn audio_root_items(&self, cx: &App) -> Vec<DrawerItem> {
        let mut items = Vec::new();
        if irori_services::audio::PER_GAME {
            items.push(DrawerItem::plain(DrawerRow::GameVolume));
        }
        items.extend([
            DrawerItem::plain(DrawerRow::SystemVolume),
            DrawerItem::plain(DrawerRow::OpenAudioOutputs),
            DrawerItem::plain(DrawerRow::OpenMicrophone),
        ]);
        if self.brightness.is_some() {
            items.push(DrawerItem::plain(DrawerRow::Brightness));
        }
        if self.game_audio.game.is_none() && irori_services::audio::PER_GAME {
            items.swap(0, 1);
        }
        if let Some(first) = items.first_mut() {
            first.section = Some(SectionHeader::AudioLevels)
        }
        items.push(DrawerItem::headed(
            SectionHeader::Favorites,
            DrawerRow::Panel(super::panel::Control::VolumeNotice),
        ));
        items.push(DrawerItem::plain(DrawerRow::Panel(
            super::panel::Control::VolumeStep,
        )));
        let np = &models(cx).now_playing.read(cx).state;
        if np.active_player().is_some() {
            items.push(DrawerItem::headed(
                SectionHeader::Media,
                DrawerRow::MediaPlayPause,
            ));
            items.push(DrawerItem::plain(DrawerRow::MediaVolume));
            if np.players.len() > 1 {
                items.push(DrawerItem::plain(DrawerRow::MediaSwitchPlayer));
            }
        }
        items
    }

    fn device_list(&self, input: bool) -> &[AudioOutput] {
        if input {
            &self.devices.inputs
        } else {
            &self.audio_outputs
        }
    }

    pub(super) fn device_label(&self, input: bool) -> SharedString {
        selected(self.device_list(input))
            .map(|out| SharedString::from(out.name.clone()))
            .unwrap_or_else(|| t("bigpicture.overlay.output_unavailable"))
    }

    pub(super) fn device_items(&self, input: bool) -> Vec<DrawerItem> {
        let devices = self.device_list(input);
        let mut items = Vec::new();
        if input && selected(devices).is_some() && self.game_audio.microphone.is_some() {
            items.push(DrawerItem::headed(
                SectionHeader::AudioLevels,
                DrawerRow::InputVolume,
            ));
        }
        items.extend(devices.iter().map(|dev| {
            DrawerItem::plain(DrawerRow::SelectDevice {
                input,
                id: dev.id.clone(),
                name: dev.name.clone(),
                active: dev.current,
            })
        }));
        items
    }

    pub(super) fn refresh_audio(&mut self, cx: &mut Context<Self>) {
        self.fetch_devices(None, cx);
    }

    pub(super) fn fetch_devices(&mut self, switch: Option<(bool, String)>, cx: &mut Context<Self>) {
        if self.devices.writing {
            return;
        }
        let id = self.game_id.clone();
        let b = irori_ui::backend(cx);
        self.devices.generation = self.devices.generation.wrapping_add(1);
        let generation = self.devices.generation;
        self.devices.writing = switch.is_some();
        let menu = self.stack.current() == DrawerPane::Root(DrawerTab::Menu);
        let task = irori_ui::state::run_infallible(cx, async move {
            let wrote = if let Some((input, device)) = &switch {
                let result = if *input {
                    b.hw.set_audio_input(device).await
                } else {
                    b.hw.set_audio_output(&id, device).await
                };
                if let Err(err) = result {
                    tracing::warn!(?err, "overlay audio device change failed");
                    false
                } else {
                    true
                }
            } else {
                false
            };
            let levels = b.hw.audio(&id).await.unwrap_or_default();
            if menu {
                return (levels, None, None);
            }
            let (outputs, inputs) = futures::join!(b.hw.audio_outputs(), b.hw.audio_inputs());
            let devices = (outputs.unwrap_or_default(), inputs.unwrap_or_default());
            let confirmed = switch.map(|(input, device)| {
                wrote
                    && selected(if input { &devices.1 } else { &devices.0 })
                        .is_some_and(|dev| dev.id == device)
            });
            (levels, Some(devices), confirmed)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if generation != this.devices.generation {
                    return;
                }
                this.devices.writing = false;
                let focus = this.focused_item(cx);
                if let Some((audio, devices, confirmed)) = result {
                    this.game_audio = audio;
                    if let Some((outputs, inputs)) = devices {
                        this.audio_outputs = outputs;
                        this.devices.inputs = inputs;
                    }
                    match confirmed {
                        Some(true) => this.status_banner = None,
                        Some(false) => this.set_status(t("bigpicture.quick.live_failed"), true, cx),
                        None => {}
                    }
                }
                let focus = match focus {
                    Some(DrawerRow::GameVolume)
                        if this.game_audio.game.is_none() && this.game_audio.system.is_some() =>
                    {
                        Some(DrawerRow::SystemVolume)
                    }
                    Some(DrawerRow::SystemVolume)
                        if this.game_audio.system.is_none() && this.game_audio.game.is_some() =>
                    {
                        Some(DrawerRow::GameVolume)
                    }
                    other => other,
                };
                this.restore_focus(focus, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn change_audio(
        &mut self,
        target: VolumeTarget,
        delta: Option<i32>,
        cx: &mut Context<Self>,
    ) {
        if self.devices.writing {
            return;
        }
        let level = match target {
            VolumeTarget::Microphone => self.game_audio.microphone,
            VolumeTarget::System => self.game_audio.system,
            VolumeTarget::Game => self.game_audio.game,
        };
        let Some(volume) = level else {
            self.refresh_audio(cx);
            return;
        };
        // The backend unmutes when changing a level. Require an explicit
        // microphone toggle before applying any input gain change.
        if target == VolumeTarget::Microphone && volume.muted && delta.is_some() {
            return;
        }
        let expected = selected(&self.devices.inputs).map(|input| input.id.clone());
        let b = irori_ui::backend(cx);
        let id = self.game_id.clone();
        self.devices.writing = true;
        self.devices.generation = self.devices.generation.wrapping_add(1);
        let task = irori_ui::run(cx, async move {
            if target == VolumeTarget::Microphone {
                let inputs = b.hw.audio_inputs().await?;
                anyhow::ensure!(
                    same_input(&inputs, expected.as_deref()),
                    "microphone changed"
                );
                let now = b.hw.audio(&id).await?.microphone;
                anyhow::ensure!(
                    now.is_some_and(|v| v.muted == volume.muted),
                    "microphone state changed"
                );
            }
            match delta {
                Some(step) => b.hw.change_volume(&id, target, step).await,
                None => b.hw.toggle_mute(&id, target).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.devices.writing = false;
                match result {
                    Ok(levels) => {
                        let focus = this.focused_item(cx);
                        this.game_audio = levels;
                        this.restore_focus(focus, cx);
                        this.status_banner = None;
                    }
                    Err(err) => {
                        tracing::debug!(?err, "overlay volume change rejected");
                        this.set_status(t("bigpicture.quick.live_failed"), true, cx);
                        this.refresh_audio(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn do_not_target_a_replacement_microphone_or_guess_when_readback_fails() {
        let inputs = [AudioOutput {
            id: "usb".into(),
            name: "USB".into(),
            current: true,
        }];
        assert!(same_input(&inputs, Some("usb")));
        assert!(!same_input(&inputs, Some("headset")));
        assert!(!same_input(&inputs, None));
        assert!(!same_input(&[], Some("usb")));
    }
}
