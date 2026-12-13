# Raspberry Pi Zero / Zero W (BCM2835) — implementation scoping

Status: **not implemented**. This document is the exact missing-crate
specification for a future `bcm2835` machine (Zero, Zero W, 1 Model B/B+),
based on inspection of the current tree. It is the deliverable for the
"implement if feasible with existing cores" question: the existing cores
can very likely execute an ARMv6 kernel, but there is no BCM2835 machine
to run it on, and building one is a new-crate project (estimate below),
not a board-definition flip.

## What exists today

| Piece | Exists? | Where |
|---|---|---|
| ARMv7-A CPU model (Cortex-A7/A12 presets) | yes | `arm-a32/src/model.rs` (`CORTEX_A7` MIDR `0x410fc075`, `CORTEX_A12` `0x410fc0d1`); `Cpu::set_model` allows a machine to supply its own `CpuModel` |
| ARM1176JZF-S (ARMv6K) CPU preset | **no** | needs a new `CpuModel` const: MIDR `0x410fb767`, ID_PFR0 arch=6, no Thumb-2/NEON, VFPv2 FPSID/MVFR values from the ARM1176 TRM; `arm-a32` execution is ARMv7 semantics underneath (superset decode — an ARMv6-built kernel only emits ARMv6/Thumb-1, which the decoder covers; CP15 cache/TLB ops are largely shared) |
| Unicorn/QEMU fallback CPU | **no** | no unicorn dependency anywhere in the workspace manifests; adding one is a new C-library backend, disproportionate here |
| BCM2835 machine (SoC, bus map) | **no** | `bcm2837` is the nearest sibling (BCM2837 @ `0x3f000000`); BCM2835 peripherals sit at `0x7e000000` (phys `0x20000000`) |
| BCM2835 interrupt controller | **no** | single ARMINT block @ `0x2000b200`-ish (IRQ1/2/FIQ enables at 2835 offsets), unlike BCM2836/7's per-core local controller + ARMCTRL split in `bcm2837/src/intc.rs`. A trimmed ArmCtrl-only variant is the main new peripheral work |
| Reusable peripherals | yes | PL011 (`peripherals/src/pl011.rs`), mini-UART aux (`bcm2837/src/periph.rs`), GPIO/DMA/I2C (`bcm2711/src/{gpio,dma,i2c}.rs`, already reused by bcm2837), SDHOST (`bcm2837/src/sdhost.rs`), DWC2 USB (`bcm2711/src/dwc2.rs` + `emu-core` usb devices), system timer/mailbox/watchdog/RNG/thermal (bcm2837 `periph.rs`/`mailbox.rs`) |
| Firmware-style boot (`config.txt`/`cmdline.txt`/`kernel.img`) | partial | `bcm2837/src/boot.rs::read_sd_boot` is model-aware (`config_sections` per `Model`); a BCM2835 Model enum + `[pi1]` sections slot into it, but the boot crate currently lives inside bcm2837 |
| FDT generation | partial | `bcm2837/src/fdt.rs` generates the reduced tree (compatible strings follow the vendor `bcm2835` tree); a 2835 variant needs its own compatible/IRQ-cell values, no new machinery |
| CLI board plumbing | yes pattern | `cli/src/pi3.rs` (`--board pi3b --model …`) via `serial_board::run`; a `--board pi1b/zerow` adapter follows the same shape |
| Guest images | downloadable | firmware `boot/kernel.img` (ARMv6) + Alpine armhf `busybox-static` (v3.20 `armhf` apk, same pinning style as the aarch64 fixture) |

## Minimal machine specification (first milestone: boot to shell)

New crate `bcm2835/` (mirrors `bcm2837/` layout):

- `src/lib.rs` — `Model { Zero, ZeroW, Pi1B, Pi1BPlus }`: RAM 512 MiB
  (Zero/ZeroW/1B+; 256 MiB acceptable for early 1B), `gpu_mb` 64–128,
  `config_sections` (`[pi1]`, `[board-type=0x9/0xc/0x10…]` per vendor
  `config.txt` filters), revision strings for the DT `model` node.
- `src/machine.rs` — single `arm-a32` core with the ARM1176JZF-S
  `CpuModel` preset (above), `Soc` reusing: PL011 (console, ttyAMA0 —
  Pi 1/Zero console is PL011, unlike Pi3's mini-UART), aux mini-UART,
  mailbox, SDHOST, DWC2 (keyboard/tablet/storage via the existing
  `emu-core::usb` devices), GPIO, I2C0/1, SPI0, DMA (bcm2835-dma),
  system timer, watchdog, RNG, thermal. New: trimmed ARMINT controller
  (no per-core local block). Bus window at `0x20000000`–`0x20ffffff`
  peripherals, RAM below GPU carve-out like bcm2837.
- `src/boot.rs` — reuse/extend `read_sd_boot` for `kernel.img`
  (ARMv6 exception-vector entry convention differs: Pi1 kernel entry
  is the `0x8000` load address path the firmware uses, not the ARM64
  `kernel8` protocol — `boot_linux` needs an ARM32 entry variant).
- `src/fdt.rs` — reduced tree: `brcm,bcm2835` compatible, PL011
  `arm,pl011`, dwc2 `brcm,bcm2835-usb`, sdhost, i2c/spi/gpio nodes.
- `cli/src/pi1.rs` — `--board pi1b|zerow --sd|--kernel/--initrd`,
  `--net` none/local/nat via the same `connect_network` (no Ethernet
  hardware on any BCM2835 board — Zero has none, 1B+ has LAN9512 USB
  Ethernet over DWC2 if a later milestone wants it; v1 scope: no NIC,
  matching Zero2W's host-hooks-only surface).
- Tests: `tests/` machine boot smoke (kernel to shell on serial),
  snapshot round-trip.

## Risks / unknowns (why this is not a weekend flip)

1. **CPU identity vs execution**: kernel ARMv6 builds (`proc-v6`)
   identify ARM1176 by MIDR part `0xb76`. With the preset above the
   kernel should select the ARMv6K path; but CP15 implementation-defined
   registers the kernel probes (e.g. DMA/cache lockdown, `CP15 c7`
   variants) are ARMv7-modeled in `arm-a32` — early-boot hangs would
   surface here first. Mitigation: preset values from the ARM1176 TRM,
   not invented.
2. **ARMINT IRQ numbering** differs from the 2836/7 controller the
   existing drivers in-tree assume; the trimmed controller must match
   the vendor DT interrupt cells for the 2835 tree or drivers misroute.
3. **VideoCore mailbox property tags** for framebuffer allocation in
   `bcm2837/src/mailbox.rs` are mostly shared, but 2835 firmware tag
   responses (e.g. overclock/voltage) differ in places — boot notes in
   `read_sd_boot` already surface unknown tags as notes, not failures.
4. **No Ethernet on any BCM2835 board except 1B+ (USB LAN9512)** —
   gateway/DHCP proofs are out of scope for Zero/Zero W by hardware.

## Estimate

~1,400–2,000 new lines in the new crate + ~200 in CLI, reusing roughly
half of bcm2837's peripheral wiring. Realistic effort: several focused
days including kernel-bring-up debugging (CPU-id/CP15 unknowns dominate).
Recommended first milestone: direct-kernel boot (`kernel.img` +
initramfs, no SD/firmware) to a serial shell, mirroring how Pi3 was
brought up — that isolates CPU/interrupt-controller risk from the
firmware/SD path.
