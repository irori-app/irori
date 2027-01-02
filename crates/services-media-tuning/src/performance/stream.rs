//! One meter per watched launch. Open and tick on a blocking worker only.
//! The Windows HUD uses only fresh per-game RTSS statistics for its 1% low.
#[cfg(any(target_os = "linux", test))]
use super::FrameWindow;
use super::{FrameReading, Reading, SystemSample};
use irori_core::GameId;
#[cfg(windows)]
use irori_platform::game_window::{DrawerFocus, DrawerTarget, ForegroundWindow};
use irori_services::Backend;

#[derive(Default)]
pub struct LiveMeter {
    #[cfg(any(target_os = "linux", test))]
    history: FrameWindow,
    #[cfg(target_os = "linux")]
    stream: Option<irori_platform::game_window::PresentationStream>,
    #[cfg(windows)]
    sensors: Option<irori_rtss::telemetry::WindowsTelemetryCollector>,
    #[cfg(windows)]
    target: Option<DrawerTarget>,
    #[cfg(windows)]
    rtss: irori_rtss::shared_memory::GameFrameReader,
    retry: u8,
}
impl LiveMeter {
    #[cfg(any(target_os = "linux", test))]
    fn intervals(&mut self, times: &[f32], source: &'static str) -> Option<FrameReading> {
        let (fps, low) = self.history.record(times)?;
        (fps.is_finite() && fps > 0.).then(|| FrameReading {
            fps,
            ms: 1000. / fps,
            low,
            source,
        })
    }

    #[cfg(target_os = "linux")]
    pub fn tick(&mut self, backend: &Backend, id: &GameId, system: SystemSample) -> Reading {
        if self.stream.is_none() && self.retry == 0 {
            self.stream = irori_platform::game_window::PresentationStream::open(backend, id);
            self.retry = 4;
        }
        self.retry = self.retry.saturating_sub(1);
        let mut foreground = false;
        let mut frames = None;
        if let Some(stream) = self.stream.as_mut() {
            foreground = stream.foreground() == Some(true);
            match stream.drain_ms() {
                Ok(times) => frames = self.intervals(&times, "X11 Present"),
                Err(_) => {
                    self.stream = None;
                    self.history = Default::default();
                }
            }
        }
        Reading {
            system,
            frames,
            foreground,
        }
    }

    #[cfg(windows)]
    pub fn bind(&mut self, target: Option<DrawerTarget>) {
        self.rtss = Default::default();
        self.target = target;
    }

    #[cfg(windows)]
    pub fn tick(&mut self, backend: &Backend, id: &GameId) -> Reading {
        use irori_rtss::{
            hardware_windows::detect_windows_hud_env, telemetry::WindowsTelemetryCollector,
        };
        let sensors = self.sensors.get_or_insert_with(|| {
            WindowsTelemetryCollector::new(detect_windows_hud_env().clone())
        });
        let mut data = irori_runtime::hud::rtss_osd::RtssTelemetrySample::default();
        sensors.sample_hardware(&Default::default(), &mut data);
        let mut out = Reading {
            system: hardware(data),
            ..Default::default()
        };
        if self
            .target
            .as_ref()
            .and_then(|t| t.capture_pid(backend))
            .is_none()
        {
            self.target = None;
            self.rtss = Default::default();
            if self.retry == 0 {
                self.retry = 3;
                if let Some(front) = ForegroundWindow::capture() {
                    let launches = backend
                        .running_games()
                        .into_iter()
                        .filter_map(|g| Some((g.clone(), backend.session_started(&g)?)))
                        .collect();
                    self.target = front.bind(launches, backend).filter(|t| t.game() == id);
                }
            }
            self.retry = self.retry.saturating_sub(1);
        }
        let Some(target) = self.target.as_ref() else {
            return out;
        };
        let Some(pid) = target.capture_pid(backend) else {
            self.rtss = Default::default();
            return out;
        };
        out.foreground = target.focus(backend, None) == DrawerFocus::Game;
        out.target = Some(target.clone());
        out.frames = rtss_reading(pid, self.rtss.read(pid));
        out
    }
}

/// Check the game binding again before publishing a sample to the HUD.
#[cfg(any(windows, test))]
fn rtss_reading(
    pid: u32,
    entry: Option<irori_rtss::shared_memory::RtssAppTelemetry>,
) -> Option<FrameReading> {
    let app = entry?;
    if pid == 0
        || app.pid != pid
        || !app.fps.is_finite()
        || app.fps <= 0.
        || !app.frametime_ms.is_finite()
        || app.frametime_ms <= 0.
    {
        return None;
    }
    Some(FrameReading {
        fps: app.fps,
        ms: app.frametime_ms,
        low: app.fps_1_low.filter(|low| low.is_finite() && *low > 0.),
        source: "RTSS",
    })
}

#[cfg(any(windows, test))]
fn hardware(s: irori_runtime::hud::rtss_osd::RtssTelemetrySample) -> SystemSample {
    fn number(value: Option<f32>) -> Option<u64> {
        value
            .filter(|n| n.is_finite() && *n >= 0.)
            .map(|n| n.round() as u64)
    }
    fn percent(used: Option<f32>, total: Option<f32>) -> Option<u64> {
        let total = total.filter(|n| n.is_finite() && *n > 0.)?;
        number(Some(used? / total * 100.)).filter(|n| *n <= 100)
    }
    SystemSample {
        cpu: number(s.cpu_load_pct).filter(|n| *n <= 100),
        gpu: number(s.gpu_load_pct).filter(|n| *n <= 100),
        cpu_celsius: number(s.cpu_temp_c),
        gpu_celsius: number(s.gpu_temp_c),
        gpu_watts: number(s.gpu_power_w),
        vram: percent(s.vram_used_mb, s.vram_total_mb),
        ram: percent(s.ram_used_gb, s.ram_total_gb),
        ..Default::default()
    }
}

#[test]
fn rtss_only_reports_a_valid_sample_for_the_bound_game() {
    use irori_rtss::shared_memory::RtssAppTelemetry;
    let entry = RtssAppTelemetry {
        pid: 17,
        fps: 60.,
        frametime_ms: 16.4,
        ..Default::default()
    };
    assert!(rtss_reading(17, None).is_none());
    assert!(rtss_reading(18, Some(entry.clone())).is_none());
    assert!(
        rtss_reading(
            0,
            Some(RtssAppTelemetry {
                pid: 0,
                ..entry.clone()
            })
        )
        .is_none()
    );
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(
            rtss_reading(
                17,
                Some(RtssAppTelemetry {
                    fps: bad,
                    ..entry.clone()
                })
            )
            .is_none()
        );
        assert!(
            rtss_reading(
                17,
                Some(RtssAppTelemetry {
                    frametime_ms: bad,
                    ..entry.clone()
                })
            )
            .is_none()
        );
    }
    assert!(
        rtss_reading(17, Some(entry))
            .is_some_and(|f| f.source == "RTSS" && f.fps == 60. && f.ms == 16.4 && f.low.is_none())
    );
}

#[test]
fn rtss_preserves_fresh_lows_only_for_the_game_and_discards_invalid_lows() {
    let sample = |low| irori_rtss::shared_memory::RtssAppTelemetry {
        pid: 17,
        fps: 60.,
        frametime_ms: 16.7,
        fps_1_low: Some(low),
        ..Default::default()
    };
    assert_eq!(
        rtss_reading(17, Some(sample(32.5))).and_then(|f| f.low),
        Some(32.5)
    );
    assert!(rtss_reading(18, Some(sample(32.5))).is_none());
    for bad in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(
            rtss_reading(17, Some(sample(bad))).is_some_and(|f| f.fps == 60. && f.low.is_none())
        );
    }
}

#[test]
fn sensors_require_valid_totals_and_frame_gaps_reset_lows() {
    let s = hardware(irori_runtime::hud::rtss_osd::RtssTelemetrySample {
        gpu_load_pct: Some(f32::NAN),
        ram_used_gb: Some(8.),
        ram_total_gb: Some(16.),
        vram_used_mb: Some(42.),
        vram_total_mb: Some(0.),
        ..Default::default()
    });
    assert_eq!((s.gpu, s.ram, s.vram), (None, Some(50), None));
    let mut meter = LiveMeter::default();
    assert_eq!(
        meter.intervals(&[10.; 100], "test").and_then(|f| f.low),
        Some(100.)
    );
    assert!(meter.intervals(&[], "test").is_none());
    assert!(
        meter
            .intervals(&[10.], "test")
            .is_some_and(|f| f.low.is_none())
    );
}
