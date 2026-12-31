//! One bounded off-thread read of host counters. Sensors are optional.
use std::fs;
use std::time::Duration;

#[derive(Default, Clone)]
pub struct SystemSample {
    pub cpu: Option<u64>,
    pub ram: Option<u64>,
    pub gpu: Option<u64>,
    pub cpu_celsius: Option<u64>,
    pub gpu_celsius: Option<u64>,
    pub gpu_watts: Option<u64>,
    pub vram: Option<u64>,
    pub adapters: Vec<(String, String)>,
}

fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
    let mut ticks = stat.lines().next()?.split_whitespace();
    if ticks.next()? != "cpu" {
        return None;
    }
    let mut total = 0_u64;
    let mut idle = 0_u64;
    // Guest ticks are included in user/nice.
    for i in 0..8 {
        let count = ticks.next()?.parse::<u64>().ok()?;
        total = total.checked_add(count)?;
        if matches!(i, 3 | 4) {
            idle = idle.checked_add(count)?;
        }
    }
    Some((total, idle))
}
fn utilization(before: (u64, u64), after: (u64, u64)) -> Option<u64> {
    let span = after.0.checked_sub(before.0)?;
    let idle = after.1.checked_sub(before.1)?;
    span.checked_sub(idle)?.checked_mul(100)?.checked_div(span)
}

/// Slots for the frame generation editor, including direct entry via pinned shortcuts.
pub fn gpu_adapters() -> Vec<(String, String)> {
    let (cards, _) = irori_runtime::graphics::cached_host_gpus();
    cards.iter().map(|a| (a.slot.clone(), a.name())).collect()
}

/// Host load, not per-process FPS. Missing sensors remain absent.
pub fn sample_system() -> SystemSample {
    if !cfg!(target_os = "linux") {
        return SystemSample::default();
    }
    let read = || {
        fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| cpu_ticks(&s))
    };
    let before = read();
    let adapters = gpu_adapters();
    let ram = fs::read_to_string("/proc/meminfo")
        .ok()
        .filter(|s| s.contains("MemAvailable:"))
        .and_then(|s| {
            let memory = irori_runtime::sysinfo::parse_meminfo(&s);
            memory.used.checked_mul(100)?.checked_div(memory.total)
        });
    let gpu = fs::read_dir("/sys/class/drm")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .strip_prefix("card")
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .map(|entry| entry.path().join("device"))
        .filter_map(|path| Some((percent(read_number(&path, "gpu_busy_percent")?)?, path)))
        .max_by_key(|(busy, _)| *busy);
    let mut sample = SystemSample {
        ram,
        adapters,
        ..Default::default()
    };
    sample.cpu_celsius = hwmon(std::path::Path::new("/sys/class/hwmon"))
        .filter(|dir| {
            fs::read_to_string(dir.join("name")).is_ok_and(|name| {
                matches!(
                    name.trim(),
                    "coretemp" | "k10temp" | "zenpower" | "cpu_thermal"
                )
            })
        })
        .filter_map(|dir| temperature(&dir))
        .max();
    if let Some((busy, device)) = gpu {
        sample.gpu = Some(busy);
        sample.vram = read_number(&device, "mem_info_vram_used")
            .and_then(|used| {
                used.checked_mul(100)?
                    .checked_div(read_number(&device, "mem_info_vram_total")?)
            })
            .and_then(percent);
        for dir in hwmon(&device.join("hwmon")) {
            sample.gpu_celsius = sample.gpu_celsius.or_else(|| temperature(&dir));
            sample.gpu_watts = sample.gpu_watts.or_else(|| {
                read_number(&dir, "power1_average")
                    .or_else(|| read_number(&dir, "power1_input"))
                    .map(|v| v / 1_000_000)
            });
        }
    }
    sample.cpu = before.and_then(|start| {
        std::thread::sleep(Duration::from_millis(120));
        utilization(start, read()?)
    });
    sample
}

fn read_number(dir: &std::path::Path, key: &str) -> Option<u64> {
    fs::read_to_string(dir.join(key)).ok()?.trim().parse().ok()
}

fn percent(n: u64) -> Option<u64> {
    (n <= 100).then_some(n)
}

fn hwmon(root: &std::path::Path) -> impl Iterator<Item = std::path::PathBuf> {
    fs::read_dir(root)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

fn temperature(dir: &std::path::Path) -> Option<u64> {
    read_number(dir, "temp1_input")
        .filter(|v| (1_000..=150_000).contains(v))
        .map(|v| v / 1_000)
}

#[test]
fn sample_omits_invalid_ticks_and_ignores_guests() {
    assert_eq!(cpu_ticks("cpu 40 2 1 40 10 2 3 2 10 8"), Some((100, 50)));
    assert_eq!(cpu_ticks("cpu 1 2"), None);
    assert_eq!(utilization((100, 50), (200, 80)), Some(70));
    assert_eq!(utilization((100, 50), (100, 50)), None);
    assert_eq!(utilization((100, 50), (50, 20)), None);
}

/// Presentation statistics use the same slowest-percent convention as the desktop HUD.
#[derive(Default, Clone)]
pub struct FrameWindow(std::collections::VecDeque<f32>);

impl FrameWindow {
    pub fn record(&mut self, times: &[f32]) -> Option<(f32, Option<f32>)> {
        use irori_runtime::hud::rtss_osd::compute_frametime_stats;
        if times.is_empty() {
            self.0.clear();
            return None;
        }
        self.0.extend(times.iter().copied());
        self.0.drain(..self.0.len().saturating_sub(600));
        let avg = compute_frametime_stats(times)?.avg_fps;
        let low = if self.0.len() >= 100 {
            compute_frametime_stats(self.0.make_contiguous()).map(|s| s.low_1_fps)
        } else {
            None
        };
        Some((avg, low))
    }
}
#[test]
fn frame_history_has_warmup_and_expires_on_missing_data() {
    let mut frames = FrameWindow::default();
    assert_eq!(frames.record(&[20.; 99]), Some((50., None)));
    assert_eq!(frames.record(&[40.]), Some((25., Some(25.))));
    assert_eq!(frames.record(&[]), None);
    assert_eq!(frames.record(&[10.]), Some((100., None)));
}
