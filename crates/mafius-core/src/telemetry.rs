use serde::{Deserialize, Serialize};

/// Pure user-mode live telemetry snapshot returned to the Overview ring gauges.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LiveTelemetrySample {
    pub cpu_usage_pct: f32,
    pub gpu_usage_pct: Option<f32>,
    pub gpu_temp_c: Option<u32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_usage_pct: f32,
    pub gpu_source: String,
}

/// Raw 100-nanosecond tick counters returned by Win32 `GetSystemTimes`.
/// Note: on Windows, `kernel` includes `idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTickSample {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

impl CpuTickSample {
    #[inline]
    pub const fn new(idle: u64, kernel: u64, user: u64) -> Self {
        Self { idle, kernel, user }
    }

    /// Combines Win32 `FILETIME` low/high 32-bit parts into a 64-bit tick count.
    #[inline]
    pub const fn filetime_to_u64(low: u32, high: u32) -> u64 {
        ((high as u64) << 32) | (low as u64)
    }
}

/// Computes CPU utilization percentage `[0.0, 100.0]` from two `GetSystemTimes` snapshots.
///
/// Returns `0.0` cleanly on the initial baseline (`prev == None`), zero elapsed ticks,
/// counter regressions, or non-finite intermediate values.
pub fn compute_cpu_usage_pct(prev: Option<CpuTickSample>, curr: CpuTickSample) -> f32 {
    let Some(prev) = prev else {
        return 0.0;
    };

    let idle_delta = curr.idle.saturating_sub(prev.idle);
    let kernel_delta = curr.kernel.saturating_sub(prev.kernel);
    let user_delta = curr.user.saturating_sub(prev.user);

    let total_delta = kernel_delta.saturating_add(user_delta);
    if total_delta == 0 {
        return 0.0;
    }

    // `kernel_delta` includes `idle_delta` on Windows; saturating_sub guards anomalies.
    let busy_delta = total_delta.saturating_sub(idle_delta);
    let pct = (busy_delta as f64 / total_delta as f64) * 100.0;
    if !pct.is_finite() {
        return 0.0;
    }
    (pct as f32).clamp(0.0, 100.0)
}

/// Converts Win32 `GlobalMemoryStatusEx` physical byte counts to `(used_gb, total_gb, usage_pct)`.
pub fn compute_ram_stats(total_bytes: u64, avail_bytes: u64) -> (f32, f32, f32) {
    const BYTES_PER_GIB: f64 = 1_073_741_824.0;
    if total_bytes == 0 {
        return (0.0, 0.0, 0.0);
    }
    let clamped_avail = avail_bytes.min(total_bytes);
    let used_bytes = total_bytes.saturating_sub(clamped_avail);

    let total_gb = (total_bytes as f64 / BYTES_PER_GIB) as f32;
    let used_gb = (used_bytes as f64 / BYTES_PER_GIB) as f32;
    let usage_pct = ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32;
    (used_gb, total_gb, usage_pct)
}

/// Aggregates PDH `\GPU Engine(*)\Utilization Percentage` counter instances.
///
/// Sums per-PID utilization for `engtype_3D`, `engtype_Copy`, and `engtype_Graphics_1`
/// and returns the maximum across those engines clamped to `0.0..=100.0`.
/// Returns `None` if no valid entries for those engines are present.
pub fn aggregate_gpu_pdh_samples<S: AsRef<str>>(entries: &[(S, f64)]) -> Option<f32> {
    let mut sum_3d = 0.0f64;
    let mut sum_copy = 0.0f64;
    let mut sum_gfx1 = 0.0f64;
    let mut seen_any = false;

    for (name, raw_val) in entries {
        if !raw_val.is_finite() || *raw_val < 0.0 {
            continue;
        }
        let lower = name.as_ref().to_ascii_lowercase();
        if lower.contains("engtype_3d") {
            sum_3d += *raw_val;
            seen_any = true;
        } else if lower.contains("engtype_copy") {
            sum_copy += *raw_val;
            seen_any = true;
        } else if lower.contains("engtype_graphics_1") {
            sum_gfx1 += *raw_val;
            seen_any = true;
        }
    }

    if !seen_any {
        return None;
    }

    let peak = sum_3d.max(sum_copy).max(sum_gfx1);
    Some((peak as f32).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_first_sample_returns_zero_cleanly() {
        let s = CpuTickSample::new(1000, 2000, 500);
        assert_eq!(compute_cpu_usage_pct(None, s), 0.0);
    }

    #[test]
    fn cpu_delta_math_accounts_for_kernel_including_idle() {
        let prev = CpuTickSample::new(1_000, 1_500, 500);
        // +750 idle, +850 kernel (so 100 busy kernel), +150 user => total=1000, busy=250 => 25%
        let curr = CpuTickSample::new(1_750, 2_350, 650);
        let pct = compute_cpu_usage_pct(Some(prev), curr);
        assert!((pct - 25.0).abs() < 1e-4, "expected 25.0%, got {pct}");
    }

    #[test]
    fn cpu_delta_handles_zero_elapsed_and_extremes() {
        let base = CpuTickSample::new(500, 1_000, 250);
        // Zero-division safety when counters have not advanced
        assert_eq!(compute_cpu_usage_pct(Some(base), base), 0.0);

        // 100% idle (kernel delta == idle delta, user delta == 0)
        let all_idle = CpuTickSample::new(1_500, 2_000, 250);
        assert_eq!(compute_cpu_usage_pct(Some(base), all_idle), 0.0);

        // 100% busy (idle delta == 0, kernel+user > 0)
        let all_busy = CpuTickSample::new(500, 1_600, 650);
        assert_eq!(compute_cpu_usage_pct(Some(base), all_busy), 100.0);

        // Counter regression / idle anomaly safely clamps to 0.0 without panicking
        let regressed = CpuTickSample::new(100, 200, 50);
        assert_eq!(compute_cpu_usage_pct(Some(base), regressed), 0.0);

        let idle_gt_total = CpuTickSample::new(5_000, 1_100, 260);
        assert_eq!(compute_cpu_usage_pct(Some(base), idle_gt_total), 0.0);
    }

    #[test]
    fn filetime_combines_low_and_high_parts() {
        assert_eq!(
            CpuTickSample::filetime_to_u64(0x1234_5678, 0x0000_0001),
            0x0000_0001_1234_5678
        );
    }

    #[test]
    fn ram_stats_converts_gib_and_guards_edge_cases() {
        let total_32g = 32u64 * 1_073_741_824;
        let avail_18g = 18u64 * 1_073_741_824;
        let (used, total, pct) = compute_ram_stats(total_32g, avail_18g);
        assert!((used - 14.0).abs() < 1e-4);
        assert!((total - 32.0).abs() < 1e-4);
        assert!((pct - 43.75).abs() < 1e-3);

        // Zero-division safety
        assert_eq!(compute_ram_stats(0, 0), (0.0, 0.0, 0.0));

        // Avail > total clamps cleanly to 0 used / 0%
        let (u2, t2, p2) = compute_ram_stats(total_32g, total_32g + 4096);
        assert_eq!(u2, 0.0);
        assert!((t2 - 32.0).abs() < 1e-4);
        assert_eq!(p2, 0.0);
    }

    #[test]
    fn pdh_gpu_aggregation_sums_engines_clamps_and_falls_back() {
        let samples = vec![
            ("pid_100_luid_0x0_phys_0_eng_0_engtype_3D", 14.5),
            ("pid_200_luid_0x0_phys_0_eng_0_engtype_3D", 23.5),
            ("pid_300_luid_0x0_phys_0_eng_1_engtype_Copy", 9.0),
            ("pid_400_luid_0x0_phys_0_eng_2_engtype_VideoDecode", 80.0),
            ("pid_500_luid_0x0_phys_0_eng_0_engtype_3D", f64::NAN),
        ];
        assert_eq!(aggregate_gpu_pdh_samples(&samples), Some(38.0));

        // Fallback to Copy / Graphics_1 when 3D is idle
        let fallback = vec![
            ("pid_100_engtype_3D", 0.0),
            ("pid_200_engtype_Copy", 42.25),
            ("pid_300_engtype_Graphics_1", 12.0),
        ];
        assert_eq!(aggregate_gpu_pdh_samples(&fallback), Some(42.25));

        // Clamps above 100.0
        let over = vec![
            ("pid_1_engtype_3D", 70.0),
            ("pid_2_engtype_3D", 55.0),
        ];
        assert_eq!(aggregate_gpu_pdh_samples(&over), Some(100.0));

        // Empty or unrelated engines returns None
        let empty: Vec<(&str, f64)> = vec![];
        assert_eq!(aggregate_gpu_pdh_samples(&empty), None);
        assert_eq!(
            aggregate_gpu_pdh_samples(&[("pid_1_engtype_VideoDecode", 50.0)]),
            None
        );
    }
}
