use crate::types::{DisplayInfo, GpuInfo, MemoryInfo, SystemProfile, TimerResolutionInfo};
use serde::{Deserialize, Serialize};

/// 1. 60 Hz Display Trap check.
///
/// Flags ONLY if the display supports >= 120 Hz at the current resolution AND is running <= 60 Hz.
pub fn is_display_refresh_trap(current_refresh_hz: u32, max_refresh_hz: Option<u32>) -> bool {
    match max_refresh_hz {
        Some(max_hz) => max_hz >= 120 && current_refresh_hz > 0 && current_refresh_hz <= 60,
        None => false,
    }
}

/// Returns true if the memory type label represents soldered/mobile LPDDR memory
/// where desktop BIOS XMP/EXPO profiles do not apply.
pub fn is_lpddr_memory_type(memory_type: Option<&str>) -> bool {
    memory_type
        .map(|t| t.trim().to_ascii_uppercase().starts_with("LPDDR"))
        .unwrap_or(false)
}

/// 2. RAM XMP/EXPO Sanity Check.
///
/// Flags ONLY desktop DDR5 <= 4800 MT/s or DDR4 <= 2400 MT/s.
/// Explicitly skips laptops/mobile enclosures, SODIMM modules, and LPDDR memory.
pub fn is_ram_xmp_warning(
    memory_type: Option<&str>,
    speed_mts: Option<u32>,
    is_mobile_platform: bool,
    form_factor: Option<&str>,
) -> bool {
    if is_mobile_platform || is_lpddr_memory_type(memory_type) {
        return false;
    }
    if let Some(ff) = form_factor {
        if ff.trim().eq_ignore_ascii_case("SODIMM") {
            return false;
        }
    }
    let Some(speed) = speed_mts else {
        return false;
    };
    if speed == 0 {
        return false;
    }
    let Some(mtype) = memory_type else {
        return false;
    };
    match mtype.trim().to_ascii_uppercase().as_str() {
        "DDR5" => speed <= 4800,
        "DDR4" => speed <= 2400,
        _ => false,
    }
}

/// 3. GPU PCIe Link Width check (CRITICAL: width-only, NEVER warn on Gen/speed drop at idle).
///
/// Flags ONLY when CurrentLinkWidth < MaxLinkWidth (e.g. x8 on an x16 card).
pub fn is_pcie_link_width_warning(current_width: Option<u32>, max_width: Option<u32>) -> bool {
    match (current_width, max_width) {
        (Some(cur), Some(max)) => cur > 0 && max > 0 && cur < max,
        _ => false,
    }
}

/// Converts Win32 `NtQueryTimerResolution(min_res, max_res, cur_res)` raw 100-ns values
/// into a structured `TimerResolutionInfo`.
/// Remember Win32's inverted order:
/// - `coarsest_100ns` (1st param `MinimumResolution`): longest interval, e.g. 156250 = 15.625 ms
/// - `finest_100ns` (2nd param `MaximumResolution`): shortest interval, e.g. 5000 = 0.500 ms
/// - `current_100ns` (3rd param `CurrentResolution`): live active resolution
pub fn build_timer_resolution_info(
    coarsest_100ns: u32,
    finest_100ns: u32,
    current_100ns: u32,
) -> TimerResolutionInfo {
    let to_ms = |v: u32| ((v as f64 / 10_000.0) * 1000.0).round() / 1000.0;
    TimerResolutionInfo {
        coarsest_100ns,
        finest_100ns,
        current_100ns,
        coarsest_ms: to_ms(coarsest_100ns),
        finest_ms: to_ms(finest_100ns),
        current_ms: to_ms(current_100ns),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayTrapFinding {
    pub display_name: String,
    pub resolution: String,
    pub current_hz: u32,
    pub max_hz: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcieWidthFinding {
    pub gpu_name: String,
    pub current_width: u32,
    pub max_width: u32,
    pub current_speed: Option<u32>,
    pub max_speed: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BottleneckAuditReport {
    pub display_refresh_traps: Vec<DisplayTrapFinding>,
    pub ram_xmp_warning: bool,
    pub ram_summary: String,
    pub gpu_pcie_warnings: Vec<PcieWidthFinding>,
    pub timer_resolution: Option<TimerResolutionInfo>,
    pub warning_count: usize,
}

/// Evaluates all 4 read-only hardware bottleneck checks from a `SystemProfile`.
pub fn evaluate_bottleneck_audits(profile: &SystemProfile) -> BottleneckAuditReport {
    let display_refresh_traps: Vec<DisplayTrapFinding> = profile
        .displays
        .iter()
        .filter_map(|d: &DisplayInfo| {
            if is_display_refresh_trap(d.refresh_hz, d.max_refresh_hz) {
                Some(DisplayTrapFinding {
                    display_name: d.name.clone(),
                    resolution: format!("{}x{}", d.width, d.height),
                    current_hz: d.refresh_hz,
                    max_hz: d.max_refresh_hz.unwrap_or(d.refresh_hz),
                })
            } else {
                None
            }
        })
        .collect();

    let mem: &MemoryInfo = &profile.memory;
    let ram_xmp_warning = is_ram_xmp_warning(
        mem.memory_type.as_deref(),
        mem.speed_mts,
        mem.is_mobile_platform,
        mem.form_factor.as_deref(),
    );
    let ram_summary = match (&mem.memory_type, mem.speed_mts) {
        (Some(mt), Some(spd)) => format!("{} GB {} @ {} MT/s", mem.total_gb, mt, spd),
        (Some(mt), None) => format!("{} GB {}", mem.total_gb, mt),
        _ => format!("{} GB", mem.total_gb),
    };

    let gpu_pcie_warnings: Vec<PcieWidthFinding> = profile
        .gpus
        .iter()
        .filter_map(|g: &GpuInfo| {
            if is_pcie_link_width_warning(g.pcie_current_width, g.pcie_max_width) {
                Some(PcieWidthFinding {
                    gpu_name: g.name.clone(),
                    current_width: g.pcie_current_width.unwrap_or(0),
                    max_width: g.pcie_max_width.unwrap_or(0),
                    current_speed: g.pcie_current_speed,
                    max_speed: g.pcie_max_speed,
                })
            } else {
                None
            }
        })
        .collect();

    let warning_count = display_refresh_traps.len()
        + usize::from(ram_xmp_warning)
        + gpu_pcie_warnings.len();

    BottleneckAuditReport {
        display_refresh_traps,
        ram_xmp_warning,
        ram_summary,
        gpu_pcie_warnings,
        timer_resolution: profile.timer_resolution.clone(),
        warning_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_refresh_trap_thresholds_prevent_false_positives() {
        // 144Hz/240Hz/360Hz monitor stuck at 60Hz or 59Hz => flag
        assert!(is_display_refresh_trap(60, Some(144)));
        assert!(is_display_refresh_trap(59, Some(240)));
        assert!(is_display_refresh_trap(60, Some(120)));

        // Standard 60Hz/75Hz/100Hz office monitor at 60Hz => NO warning
        assert!(!is_display_refresh_trap(60, Some(60)));
        assert!(!is_display_refresh_trap(60, Some(75)));
        assert!(!is_display_refresh_trap(60, Some(100)));

        // High-refresh monitor properly configured above 60Hz => NO warning
        assert!(!is_display_refresh_trap(120, Some(144)));
        assert!(!is_display_refresh_trap(144, Some(144)));
        assert!(!is_display_refresh_trap(360, Some(360)));

        // Missing or zero Hz => NO warning
        assert!(!is_display_refresh_trap(60, None));
        assert!(!is_display_refresh_trap(0, Some(240)));
    }

    #[test]
    fn ram_xmp_check_thresholds_and_laptop_lpddr_exclusions() {
        // Desktop DDR5 at JEDEC 4800 or 4000 => flag
        assert!(is_ram_xmp_warning(Some("DDR5"), Some(4800), false, Some("DIMM")));
        assert!(is_ram_xmp_warning(Some("DDR5"), Some(4000), false, None));
        // Desktop DDR5 with EXPO/XMP 6000 => OK
        assert!(!is_ram_xmp_warning(Some("DDR5"), Some(6000), false, Some("DIMM")));
        assert!(!is_ram_xmp_warning(Some("DDR5"), Some(5200), false, Some("DIMM")));

        // Desktop DDR4 at JEDEC 2133 / 2400 => flag
        assert!(is_ram_xmp_warning(Some("DDR4"), Some(2133), false, Some("DIMM")));
        assert!(is_ram_xmp_warning(Some("DDR4"), Some(2400), false, None));
        // Desktop DDR4 with XMP 3200 / 3600 => OK
        assert!(!is_ram_xmp_warning(Some("DDR4"), Some(3200), false, Some("DIMM")));
        assert!(!is_ram_xmp_warning(Some("DDR4"), Some(2666), false, Some("DIMM")));

        // Laptops, SODIMMs, and LPDDR must NEVER trigger XMP warning
        assert!(!is_ram_xmp_warning(Some("DDR5"), Some(4800), true, Some("SODIMM")));
        assert!(!is_ram_xmp_warning(Some("DDR5"), Some(4800), false, Some("SODIMM")));
        assert!(!is_ram_xmp_warning(Some("DDR4"), Some(2400), true, None));
        assert!(!is_ram_xmp_warning(Some("LPDDR5"), Some(4800), false, None));
        assert!(!is_ram_xmp_warning(Some("LPDDR5X"), Some(4267), false, None));
        assert!(!is_ram_xmp_warning(Some("LPDDR4"), Some(2133), false, None));
        assert!(!is_ram_xmp_warning(Some("DDR3"), Some(1600), false, Some("DIMM")));
    }

    #[test]
    fn pcie_link_width_only_warns_on_lane_drop_never_idle_gen_drop() {
        // x8 on x16 card => WARN
        assert!(is_pcie_link_width_warning(Some(8), Some(16)));
        assert!(is_pcie_link_width_warning(Some(4), Some(16)));
        assert!(is_pcie_link_width_warning(Some(1), Some(8)));

        // Full lane width (even if Gen drops 4 -> 1 at idle) => NO warning
        assert!(!is_pcie_link_width_warning(Some(16), Some(16)));
        assert!(!is_pcie_link_width_warning(Some(8), Some(8)));

        // Missing or invalid values => NO warning
        assert!(!is_pcie_link_width_warning(None, Some(16)));
        assert!(!is_pcie_link_width_warning(Some(16), None));
        assert!(!is_pcie_link_width_warning(Some(0), Some(16)));
    }

    #[test]
    fn timer_resolution_converts_100ns_units_with_win32_inverted_order() {
        let info = build_timer_resolution_info(156_250, 5_000, 10_000);
        assert!((info.coarsest_ms - 15.625).abs() < 0.001);
        assert!((info.finest_ms - 0.5).abs() < 0.001);
        assert!((info.current_ms - 1.0).abs() < 0.001);
    }
}
