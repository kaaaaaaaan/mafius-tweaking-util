# Mafius Tweaking Util

**Mafius Tweaking Util** is a native Windows 11 PC latency and performance utility built with **Tauri v2**, **Rust**, **React**, and **TypeScript**. It inspects live hardware, driver, power, IRQ, and security state directly via Win32 APIs and applies only verifiable, measurable tweaks—backed by dry-run diffs, immutable JSON snapshots, and read-after-write verification.

**Latest release:** [Download Mafius Tweaking Util](https://github.com/kaaaaaaaan/mafius-tweaking-util/releases/latest)

---

## Philosophy: Zero Placebo

- **No snake-oil tweaks:** Every control maps directly to a documented Windows registry value, `powercfg` GUID, Task Scheduler XML state, or native NVIDIA NVAPI DRS setting ID.
- **No hidden mutations:** Nothing changes until you inspect the exact dry-run diff and explicitly confirm.
- **Hardware-aware guardrails:** Asymmetric CPUs (Dual-CCD AMD X3D, Intel Hybrid P/E), non-NVIDIA GPUs (AMD/Intel), virtual NICs, storage controllers, and kernel anti-cheat drivers are detected automatically and respected.

---

## 8 Modules

1. **Overview** — Read-only hardware and readiness dashboard: CPU core/thread topology, GPU & driver version, SMBIOS Type 17 RAM configuration, motherboard & BIOS, EDID monitor specs, physical NICs, anti-cheat & VBS/HVCI status, live USB-to-IRQ routing summary, bottleneck audits, and Diagnostic JSON export.
2. **Gaming & Scheduler** — Windows Game Mode, Optimizations for Windowed Games (non-destructive `DirectXUserGlobalSettings` flag preservation), atomic Game Bar DVR toggle, MMCSS `NetworkThrottlingIndex` & clamped `SystemResponsiveness` (`10–90`), `Win32PrioritySeparation` 6-bit bitmask presets/decoder, HAGS (`HwSchMode`), Mouse Acceleration toggle, and DWM `OverlayMinFPS`.
3. **Power & USB/PCIe** — Clones a dedicated `Mafius Performance` power plan (never overwrites stock Windows schemes) with `PROCTHROTTLEMIN`, `PERFEPP`, `PERFCHECK`, topology-guarded Core Parking (locked on Dual-CCD X3D & Intel Hybrid P/E), C-State (`IDLEDISABLE`) guardrails, PCIe ASPM, and USB Selective Suspend.
4. **IRQ & Affinity** — Simple and Advanced views for PCI MSI/MSI-X mode and `KAFFINITY` core pinning across GPUs, USB xHCI host controllers (with live `cfgmgr32.dll` mouse/keyboard/audio tree and CPU Direct vs. Chipset classification), NICs, and HD Audio.
5. **Network & Services** — Dynamic physical-only NIC driver `Ndi\params` discovery (EEE, Power Saving, Interrupt Moderation, Flow Control, RSS, ring buffers—excluding TAP/Wintun/VPN/Hyper-V/WAN Miniport adapters) with optional single-adapter restart, DNS switcher with UDP latency benchmark and Windows 11 DoH, curated telemetry service/task pruning (`WSearch` optional), Windows Update Driver Exclusion, and Startup Bloat Auditor.
6. **GPU & Security** — Native `nvapi64.dll` DRS Base Profile power mode, shader disk cache size, per-game `Prefer Max Performance` overrides, optional NVIDIA telemetry cleanup (`NvDisplay.ContainerLocalSystem` protected), AMD Radeon controls, Universal Shader Cache cleaner, and Core Isolation (VBS / HVCI) toggle.
7. **Drivers & Firmware** — Read-only critical-stack health audit across GPU, chipset & dual-CCD X3D guard, BIOS & CPU microcode, primary NIC & audio controllers, gaming peripherals (`bcdDevice` + allowlisted vendor updater links), and GPU Driver Store duplicate tracking.
8. **Snapshots & Revert** — Immutable, timestamped JSON snapshot history with one-click LIFO rollback, per-item verification reports, and Windows System Restore Point (`Checkpoint-Computer`) creation.

### What's New in v1.2.0

- **DNS + UDP benchmark + Win11 DoH** — Switch DNS resolvers with live UDP latency benchmarking and Windows 11 DNS-over-HTTPS support.
- **Overview bottleneck audits + Diagnostic JSON export** — Actionable readiness checks plus one-click anonymized diagnostic JSON export.
- **Drivers & Firmware tab** — Read-only critical-stack health audit covering GPU, chipset/X3D, BIOS/microcode, NIC, audio, peripherals, and Driver Store duplicates.
- **AMD Radeon + Universal Shader Cache cleaner** — Native Radeon controls and cross-vendor shader cache cleanup.
- **Mouse Accel + DWM OverlayMinFPS** — Pointer precision (`SPI_SETMOUSE`) toggle and DWM `OverlayMinFPS` tuning in Gaming & Scheduler.
- **Windows Update Driver Exclusion** — Prevent Windows Update from overwriting manually installed GPU/NIC/chipset drivers.
- **Startup Bloat Auditor** — Inspect and manage high-impact startup entries directly from Network & Services.

---

## Safety Model

- **Dry-run diffs:** Every module computes and displays exact before/after values, registry hives/paths, `powercfg` GUIDs, NVDRS IDs, and reboot flags before writing anything.
- **Immutable JSON snapshots:** Before any write executes, prior state is captured atomically to `%APPDATA%\MafiusTweakingUtil\snapshots\`. Rolling back replays operations in LIFO order and cleanly deletes values and subkeys that did not exist prior to apply.
- **Read-after-write verification:** Every applied tweak and every reverted operation is immediately read back from Windows and verified against its expected value.
- **Anti-cheat & core OS protection:**
  - Hard-coded service allowlist blocks any modification to Riot Vanguard (`vgk`, `vgc`), FACEIT (`FACEIT`, `FACEITService`), Easy Anti-Cheat (`EasyAntiCheat`, `EasyAntiCheat_EOS`), BattlEye (`BEService`, `BEDaisy`), GPU display containers (`NvDisplay.ContainerLocalSystem`), Windows Defender, Audio, Networking, Input, and Core OS services.
  - Hard-coded PCI IRQ blocklist permanently locks NVMe/SATA/RAID storage controllers, PCIe root bridges, and core chipset/system devices.
  - CPU topology guardrails prevent disabling Core Parking on Dual-CCD AMD X3D and Intel Hybrid P/E processors.

---

## Tech Stack

- **Desktop runtime:** Tauri v2 (Windows, frameless native window)
- **Backend:** Rust workspace (`crates/mafius-core` pure-Rust engine + `src-tauri` Win32 host bridge using `winreg`, `windows-sys`, `cfgmgr32`, `iphlpapi`, `GetSystemFirmwareTable`, and dynamic `nvapi64.dll` FFI)
- **Frontend:** React 18, TypeScript, Tailwind CSS v4, Vite, Lucide icons

---

## Local Development & Build

### Prerequisites

- **Node.js** 20+ and **npm**
- **Rust** stable toolchain (`rustup`, MSVC target on Windows)
- **WebView2** & Windows 10/11 SDK (standard Tauri v2 Windows prerequisites)

### Commands

```bash
# Install frontend dependencies
npm install

# Run frontend preview in browser (uses deterministic mock data outside Tauri)
npm run dev

# Launch full native Tauri desktop app in dev mode
npm run tauri dev

# Build production Windows installer / executable
npm run tauri build

# Run Rust unit test suite (mafius-core + src-tauri)
cargo test

# Type-check frontend TypeScript
npx tsc --noEmit
```

> **Note:** Hardware scanning and dry-run previews work without elevation; applying HKLM registry, power plan, IRQ, service, task, or System Restore Point changes requires running as Windows Administrator.
