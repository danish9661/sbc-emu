# What sbc-emu Emulates

This page lists what works on each board and what is not emulated yet. To install and run the emulator, see [README.md](README.md) and [docs/getting-started.md](docs/getting-started.md). Networking through the OpenHW unified gateway is covered in [docs/gateway-bridge.md](docs/gateway-bridge.md); snapshots in [docs/snapshots.md](docs/snapshots.md), gdb debugging in [docs/debugging.md](docs/debugging.md), lock-step co-simulation in [docs/lockstep.md](docs/lockstep.md) / [docs/cosim.md](docs/cosim.md), the JITs in [docs/jit.md](docs/jit.md), and each GPU in its `docs/*gpu*.md` page. An item's ✅ here means a boot/test cell with a log behind it in this repository's history (scripts in `scripts/`, gateway suite in `openhw-unified-gateway/`); everything not cell-proven stays ⏳ or is marked "modelled".

## Board catalogue (all 16 boards)

The matrix below details the Raspberry Pi family. The other boards share the same `VirtualNet` / `--net` modes, snapshots, gdb, VNC and scripting host surface (see Host features), and boot in the CLI and the browser; their per-board device detail lives in their docs:

| Board (`--board`) | SoC / CPU | Notable modelled hardware | Docs |
|---|---|---|---|
| `pi4b` | BCM2711, 4× A72 | GENET, V3D GPU, Wi-Fi/BT (CYW43455), HDMI, USB-C OTG + VL805 | [raspberry-pi-4.md](docs/raspberry-pi-4.md), [gpu.md](docs/gpu.md) |
| `pi3b` | BCM2837, 4× A53 | LAN78xx/LAN95xx USB Ethernet, VC4-3D GPU, CYW43455 (3B+/3A+) | [raspberry-pi-3.md](docs/raspberry-pi-3.md), [raspberry-pi-3-gpu.md](docs/raspberry-pi-3-gpu.md) |
| `pi1b` | BCM2835, ARM1176 ×1 | PL011, GPIO, BSC/SPI, sdhost, DWC2 (no NIC) | [zero-v1-scoping.md](docs/zero-v1-scoping.md) |
| `pi5` | BCM2712 + RP1, 4× A76 | RP1 GEM Ethernet, PCIe/NVMe, RP1 USB/GPIO | [raspberry-pi-5.md](docs/raspberry-pi-5.md) |
| `asimov-head` | Pi 5 + HAT | PCM2900C USB audio codec, HAT GPIO (button/LED/buzzer) | [asimov-head.md](docs/asimov-head.md) |
| `orangepi5` | RK3588S, 4× A76 + 4× A55 | Mali-G610 GPU (Panfrost), HDMI, NVMe, GMAC | [orangepi5.md](docs/orangepi5.md), [orangepi5-gpu.md](docs/orangepi5-gpu.md) |
| `radxa-cm5` | RK3588S2 compute module | Ethernet, NVMe | [radxa-cm5.md](docs/radxa-cm5.md) |
| `asimov-mcb` | Radxa CM5 | 6× MCP2518FD CAN (SPI), LSM6DSV IMU (I2C7) | [asimov-mcb.md](docs/asimov-mcb.md) |
| `orangepi-one` | Allwinner H3, 4× A7 | Mali-400 GPU (lima), HDMI, EMAC | [orangepi-one.md](docs/orangepi-one.md) |
| `tinkerboard` | RK3288, 4× A12 | Mali-T760 GPU (Panfrost/midgard), HDMI/DSI, RGA | [tinkerboard.md](docs/tinkerboard.md), [mali-t760.md](docs/mali-t760.md) |
| `orangepi-rv` | StarFive JH7110, 4× U74 RV64 | PowerVR GPU (Vulkan), GMAC, NVMe, Wi-Fi/BT | [orangepi-rv.md](docs/orangepi-rv.md) |
| `visionfive2` | JH7110 (VisionFive 2 v1.3B) | 2× Ethernet, USB 3.0, NVMe | [visionfive2.md](docs/visionfive2.md) |
| `esp32s31` | ESP32-S31, 2× RV32IMAC | mask-ROM → Linux boot chain, PSRAM | [esp32s31.md](docs/esp32s31.md) |
| `jetson-nano` | Tegra X1, 4× A57 | Maxwell GM20B GPU (nouveau/Mesa), HDMI, SDMMC | [jetson-nano.md](docs/jetson-nano.md), [jetson-nano-gpu.md](docs/jetson-nano-gpu.md) |
| `jetson-orin-nano-4gb` | Tegra234, 6× A78AE | GA10B (Ampere) GPU: CUDA, EGL/GLES, copy engine; USB device-mode | [jetson-orin-nano.md](docs/jetson-orin-nano.md), [jetson-nano-cuda.md](docs/jetson-nano-cuda.md) |

Pi-family hardware rows the matrix does not spell out (all cell-proven on the boards that have the hardware): **Wi-Fi** — CYW43455 FullMAC emulation at the SDIO/backplane level so the stock `brcmfmac` drives it (tier W2: original driver, emulated firmware host interface; spec [wifi-brcmfmac-spec.md](docs/wifi-brcmfmac-spec.md)); **Bluetooth** on the UART-attached controllers; **audio** — I2S DAC (Pi 4) and USB audio devices (`--audio-out`, PCM2900C on the Asimov head / Orin); **GPU** — V3D (Pi 4), VC4-3D (Pi 3), Mali-G610 (OPi5), Mali-400 (OPi1), Mali-T760 (Tinker), PowerVR (OPi RV), Maxwell (Nano), GA10B (Orin), each with its own doc and guest driver path; **NVMe** over PCIe on OPi5/OPi-RV/Pi 5 (Pi 5 via RP1 PCIe).

## Host features (CLI / browser surface, every board unless noted)

- **Deterministic virtual clock**: one virtual time source per machine; the same run (`--seed N`) gives the same result. `--threads single|multi` (Pi 4 / OPi5 / Nano / Orin): multi runs one host thread per core, faster and not repeatable. `--fast-time` (opt-in): an idle wait does not sleep off the guest's lead over the wall clock.
- **Snapshots**: whole-machine save/restore (`--restore`, `--snapshot`; CPU + devices + virtual time + SD overlay + nonzero RAM, deflated) — [snapshots.md](docs/snapshots.md). Pi 1 included (round 8: script `save` at the busybox shell, `--restore` resumes that shell — a pre-snapshot shell variable reads back, 2.4 s wall; refused cleanly with a `--sd-persist` card, for another model/RAM, or for a non-Pi1 file).
- **Debugging**: gdb stub on every board (`--gdb PORT [--gdb-wait]`) — [debugging.md](docs/debugging.md); hardware watchpoints; monitor console.
- **Scripting/automation**: `--script FILE` (serial actions + assertions, used by every proof cell in this file), `--events FILE` (console/script as NDJSON on the guest clock; not on Pi 4), `--max-insns`/`--timeout` budgets, `--screenshot OUT.png`, `--serial1 FILE`.
- **Display/input**: `--shell serial|fb`, `--input serial|usb` (HID keyboard/tablet), VNC server (`--vnc :N[,password=…]`), `--display kms|fb`, `--hdmi-mode WxH`, `--no-display`.
- **Storage**: `--sd IMAGE` (firmware-style boot) / `--kernel` direct boot, `--sd-persist` (copy-on-write overlay persisted to a file; one emulator per image at a time), `--usb-drive IMAGE` (USB mass-storage stick/drive), `sbc-emu sd ls|cat` (inspect a card's FAT partition), `mkinitramfs` helper.
- **Networking host modes**: `--net nat|local|none|gateway[:ws://…]` (+ `--gateway-url`), `--net lockstep` (the board's NIC as a lock-step kernel `eth` port — OPi5/CM5/MCB/Pi 5/head), `--hostfwd tcp::HOSTPORT-:GUESTPORT` (QEMU-style port forwarding, needs `--net nat`), `--mac AA:BB:…`.
- **Co-simulation**: `--lockstep tcp:…|unix:… [--lockstep-record|--lockstep-replay]` (Agent Simulation Protocol kernel node; [lockstep.md](docs/lockstep.md)) and the older `--cosim/--can-record/--can-replay` CAN lock-step ([cosim.md](docs/cosim.md)).
- **Devices from the host**: `--camera[/--camera-source …]` (UVC webcam), `--usb-device-fwd`, `--otg-keyboard`, `--no-bluetooth`, `--cpu-crypto`, `--gpio-log`, `--spi-loopback`, `--can-log`.
- **JITs**: block JITs for all four CPU cores to AArch64 (macOS Apple silicon, Linux AArch64), x86-64 (Linux) and WebAssembly (browser); `--no-jit` forces the interpreter — [jit.md](docs/jit.md). Measured guest throughput in the cells below: ~16–20 MIPS (Pi 1 interpreted, ARM1176), ~138–260 M insn/s (Pi 3/Pi 4/Pi 5 JIT cells).
- **Browser**: the same machines compiled to WebAssembly, JIT-to-Wasm on hot code, driven from a Web Worker (`web/worker.js`); boards boot from staged assets or a visitor-supplied SD image file (`.img`/`.img.xz`/`.img.gz`, read lazily, never modified). Gateway bridge in the browser (above) works on Pi 4/Pi 3/Pi 5; `--net none` (`?net=none`) or `?gw=wss://…` selects it per page.

## Performance / memory notes

- Guest RAM is host `Vec` storage, demand-touched: a `--ram-mb 512` Pi 4 guest measures ~159 MB emulator RSS mid-run (gateway ~31 MB under the same load; see Low-RAM guest below); Pi 1 cells measure ~47 MB RSS; Pi 3/Pi 5 gateway cells ~130–180 MB. RSS figures are per-cell `VmHWM`/`/usr/bin/time -v` readings recorded with each proof.
- Every proof cell in this file is run twice: normal, and under 2× CPU throttle (`taskset -c 0-7` on this 16-core host) with identical markers/insn counts — the throttle pairs are quoted next to the cells that claim them.

## Support matrix

✅ works &nbsp;·&nbsp; <span style="color:#d32f2f">❌</span> the real board/chip has this feature, but it is not emulated (or not proven) yet &nbsp;·&nbsp; N/A the real board/chip does not have this feature

| | Pi 4B | Pi 3B+ | Pi 3B | Pi 3A+ | Zero 2 W | Pi 1 / Zero / Zero W | Pi 5 |
|---|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| CPU | A72 ×4 | A53 ×4 | A53 ×4 | A53 ×4 | A53 ×4 | ARM1176 ×1 | A76 ×4 |
| **Networking** | | | | | | | |
| Ethernet (guest NIC model) | ✅ GENET v5 | ✅ LAN7800 | ✅ LAN9500 | N/A (Wi-Fi only) | N/A (no Ethernet) | <span style="color:#d32f2f">❌</span> (1B+ has LAN9512, not modelled) | ✅ RP1 GEM |
| VirtualNet isolated (`--net local`) | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| User-mode NAT (`--net nat`) | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| Gateway bridge native CLI (`--net gateway`) | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| Gateway bridge in browser (wasm) | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| DHCP lease (gateway) | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| DNS (gateway resolver) | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅ |
| IPv6 SLAAC via gateway RA | ✅* | ✅* | ✅* | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅* |
| DNS64 + NAT64 egress | ✅* | ✅* | ✅* | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅* |
| HTTPS from guest (shipped TLS client) | ✅* | ✅* | ✅* | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | <span style="color:#d32f2f">❌</span> | ✅* |
| **Buses and storage** | | | | | | | |
| UART (serial console) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ PL011 | ✅ |
| GPIO / I2C / SPI models | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ GPIO/I2C/SPI† | ✅ |
| BME280 I2C sensor model | ✅ | ✅ | ✅ | ✅ | ✅ | ✅† | ✅ |
| SD card (image + overlay) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ PIO only‡ | ✅ |
| USB (keyboard/tablet/storage) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ DWC2 keyboard§ | ✅ |
| **Display** | | | | | | | |
| HDMI framebuffer / screenshot | ✅ | ✅ | ✅ | ✅ | ✅ | <span style="color:#d32f2f">❌</span> no display§ | ✅* |

\* Pi 1/Zero/Zero W column: the networking cells marked <span style="color:#d32f2f">❌</span> are features that exist on some boards in this combined column (1B+ USB LAN9512 Ethernet; Zero W CYW43438 Wi-Fi) but are not modelled yet; a bare N/A would be wrong for the column as a whole. Zero 2 W likewise has Wi-Fi hardware (CYW43436, not modelled), so its networking rows are <span style="color:#d32f2f">❌</span> while its Ethernet row is N/A; the bare Zero itself has no Ethernet/Wi-Fi hardware. "Rejected" CLI behaviour is proven for `--net local|nat|gateway` where a mode is offered for a board with no modelled NIC (exit 1, explanatory message, no boot attempted). Pi 1 boot/GPIO cells
(`--board pi1b --model zero|zerow|1b+`, direct kernel+initrd to
the PL011 shell, gpio529 VAL=1 on all three) are boot-proven —
see Board variants.
† Pi 1 I2C/SPI: proven at register level (round 2, `zerow`,
`scripts/pi1-bus-i2c.txt` + `scripts/pi1-bus-helper.c` `/dev/mem`
mode: BME280 chip-id 0x60, 0x77 NACKs, MCP3008 CH2 512) and via the
stock kernel's own drivers (round 6, `scripts/pi1-modules.txt`):
`scripts/pi1-modules-fixture.sh` stages the exact Linux 6.18.50+
modules (`i2c-bcm2835`, `i2c-dev`, `spi-bcm2835`, `spidev`, `roles`,
`dwc2`; raspberrypi/firmware `f72c4f4291502627265132b98db5657608594d34`,
sha256-pinned, vermagic-verified against `kernel.img`) into a
separate `cache/pi1/pi1-initramfs-modules.cpio` whose init insmods
them in dep order. With the DT driver cells added (spi `clocks` +
`cs-gpios` CE0 + `spidev@0` child — probe had failed `error -ENOENT:
could not get clk` — and i2c `clock-frequency`), `/dev/i2c-1` ACKs
0x76 and reads chip-id 0x60 through i2c-dev, and `/dev/spidev0.0`
reports mode 0 and returns MCP3008 CH2 512 through spidev.
Throttle pair (`taskset -c 0-7`): identical markers/insns, no hang.
‡ Pi 1 sdhost (PIO only — no DMA channel):
`--sd IMAGE` attaches a disk to `Soc2835.sd` (the shared Pi 3
`Sdhost` model; copy-on-write, `--sd-persist` write-through) and the
stock kernel enumerates it. With `--kernel` the boot is direct
kernel+initrd; with `--sd` alone it is firmware-style (round 8): the
card's boot partition is read as the model's firmware reads it
(`config.txt` `[pi0]`/`[pi0w]`/`[pi1]` sections, kernel defaulting
to `kernel.img`, `cmdline.txt`, the `initramfs` line — the shared
`read_sd_boot_for`, with a `kernel32_default` firmware flag for the
BCM2835's 32-bit default) and that kernel+initrd boots on the
generated DT (the card's `.dtb` is not consulted, as on Pi 3/Pi 4).
Proven (round 7, `zerow`, `scripts/pi1-sd.txt` +
`scripts/pi1-sd-fixture.sh`: 64 MiB FAT32 MBR image at 1 MiB offset
holding `MARKER.TXT` (40 B) and the 1,572,988 B modules cpio):
dmesg `sdhost-bcm2835 20202000.sdhost: unable to initialise DMA
channel. Falling back to PIO`, `loaded - DMA disabled`, `mmc0: new
high speed SDHC card at address 5bc0`, `mmcblk0: mmc0:5bc0 SBCEM
65.0 MiB`, `mmcblk0: p1`; `mount -t vfat /dev/mmcblk0p1` RC=0,
`cat MARKER.TXT` → `PI1_SD_MARKER_42 pi1 sdhost media proof`,
`wc -c` of the cpio = 1572988, and a synced guest write is visible
in-guest (9 writes) while the host image sha256 is unchanged
without `--sd-persist`. Metrics (`taskset -c 0-7`): 2.205 G insns /
4.410 s virtual / 131 s wall, RSS peak 49480 KiB, 3110 reads /
9 writes. No-card regression (`scripts/pi1-modules.txt`, same
throttle): 2.138 G insns / 4.276 s / 141 s wall, RSS 48704 KiB,
i2c/spidev/DWC2 evidence unchanged. Round 8 (same fixture, now also
staging `kernel.img` + `config.txt` + `cmdline.txt`): copy-on-write
re-checked unchanged (host sha256 identical, no `GUEST.TXT`);
`--sd-persist` writes through — host sha256 changes (`163fac4b…` →
`1418d2a4…`) and host-side `mdir`/`mtype` show `GUEST.TXT` with the
guest's synced contents, at counts identical to the COW run
(2.205 G insns / 4.410 s / 3111 reads / 8 writes; wall 94 s, RSS
48480 KiB; `taskset -c 0-7` repeat: identical markers/insns and the
same post-write sha256, wall 94 s). Firmware-style boot (`--sd` with
no `--kernel`, `scripts/pi1-sdboot.txt`): `[pi1] firmware: kernel
kernel.img (7731864 bytes), initramfs pi1-initramfs-modules.cpio,
cmdline from cmdline.txt` → `PI1SDBOOT_OK_42` after mounting the
same card (2.106 G insns / 4.212 s / 97 s wall, RSS 40092 KiB;
throttle repeat identical). No-card regression re-run throttled:
2.138 G insns / 4.276 s — identical counts to round 7, RSS 48812 KiB.
§ Pi 1 USB: DWC2 modelled at phys 0x20980000 (DT `usb@7e980000`),
bound by the stock kernel's dwc2 module (round 6, same modules
fixture): dmesg `dwc2 20980000.usb: DWC OTG Controller`,
`new USB bus registered, assigned bus number 1`, and
`/sys/bus/usb/devices/usb1` (`DWC OTG Controller`). Round 8 attaches
the USB keyboard on the DWC2 root port (the Pi 3 Zero 2 W pattern,
`scripts/pi1-usb.txt`): `usb 1-1: new full-speed USB device number
2 using dwc2`, `idVendor=1209, idProduct=0001`,
`Product: Virtual USB Keyboard`, `/sys/bus/usb/devices/1-1`,
hid-generic binds an input device, and a script-`type`d `x` arrives
on evdev as EV_KEY/KEY_X press+release (96 captured bytes;
5.154 G insns / 10.308 s virtual / ~300 s wall under load, RSS
49216 KiB; `taskset -c 0-7` repeat identical). Getting there needed
the DWC2 frame tick Pi 1 had never called (`usb.tick(now)` in
`Soc2835::update_irqs`, as Pi 3/Pi 4 do): without advancing
frames/SOF the hid interrupt URB never delivered a report. The
Pi 1 machine has no display pipeline (serial console only).
Pi 5 HDMI: ⏳ by design ("not planned", headless target) — see
`docs/raspberry-pi-5.md` "What is not there yet" for the audited
missing-piece list.
\* Pi 5 display (round 8): ✅ firmware framebuffer / screenshot — the boot
allocates the mailbox framebuffer in the top 16 MiB of RAM (outside the RAM
Linux is given, so `--ram-mb 8192` reports 8038 MiB MemTotal) and hands it to
the stock kernel as a root `simple-framebuffer` (1024×768, `a8r8g8b8`);
fbcon text written to `/dev/tty1` shows in `--screenshot` / the script's
`screenshot` command. Cell `scripts/pi5-fb.txt` (stock `kernel_2712.img` +
`bcm2712-rpi-5-b.dtb` + mkinitramfs busybox, direct boot): `/dev/fb0` present,
`virtual_size` 1024,768, clear + `PI5_FB_TEXT_42` on tty1, then the PNG is
exactly 2 colours (black + fbcon's 170,170,170) with 406 non-black pixels in
rows 2–13 (one 8×16 text row; the boot logo is cleared by the cell) — normal
1.464 G insns / 2.726 s virtual / 2.82 s wall, RSS 142800 KiB; `taskset -c 0-7`
repeat: identical PNG (sha256 `e6cca053…`), 1.464 G / 2.726 s / 2.79 s, RSS
143312 KiB. Regression: `scripts/pi5-kernel.txt` still passes (direct boot,
reboot; 1.453 G insns on the post-reboot machine / 5.08 s wall, RSS 213292 KiB),
and with `--no-display` the same script passes with no framebuffer node and
"screenshot: the display is off". Still ⏳: the HDMI/KMS pipeline
(pixelvalve×2, mop/moplet, HDMI clocks/DDC/TX, display intc/IOMMUs/syscon,
V3D) — its nodes stay disabled in the patched stock tree, so `vc4` cannot
take the display; this is the firmware simplefb console only (like
`--display fb` on Pi 4), not HDMI. The wasm `sbc_fb_render` returns this
framebuffer for Pi 5 (compile-checked; no browser cell). See
`docs/raspberry-pi-5.md` "What is not there yet" for the audited node list.
Stock-kernel IPv6 on Pi 5 remains guest-side `CONFIG_IPV6=m` (no modules
shipped) — unchanged here; the ✅\* IPv6 rows above use the fixture kernel.

\* Pi 5 browser gateway (✅ round 3, `test/sbc-f-pi5wasm`):
`bcm2712` is now a `sbc-emu-wasm` dependency; `Board::Pi5` +
`sbc_boot_pi5` (kernel, dtb, initrd, cmdline; `DirectBoot` restart
path) pumps the RP1 Ethernet's VirtualNet in `sbc_run` /
`sbc_net_bridge` (`net_external` bit 1, bridge bit 4), and
`web/worker.js` has an `os:'pi5'` case (+ `web/board.html?b=pi5`;
`tools/wasm-build.sh` stages `cache/pi5` into `web/assets/pi5`).
Headless proof (`tools/wasm-smoke-pi5.mjs`, the worker's env
imports, JIT on, 512 MiB): isolated boot to `pi5#` on ttyAMA10
(4.4 s wall, 1.33 G insns), model `Raspberry Pi 5 Model B Rev 1.0`,
`CPUS_4 A76_4 PAGE_16K`, `PAR_OK`, reboot → `REBOOT_OK` (17.3 s wall
total, 2261 JIT blocks, Node VmHWM 2092 MiB including the reboot's
second machine; `taskset -c 0-7` repeat: identical markers, 17.2 s).
Gateway cell (Node WebSocket `sbc_net_frame`, `sbc_net_mode(5)`,
the already-running :5041 gateway as a client only): DHCP lease
`192.168.4.2/24` via 192.168.4.1, ping gateway 3/3 RC=0,
`nslookup example.com` RC=0 via 192.168.4.1, 9 frames sent /
10 received over the bridge; 1.35 G insns / 9.4 s wall / 9.44 s
guest, VmHWM 1284 MiB; `taskset -c 0-7` repeat: same lease and
markers, 9.5 s wall. At that round still open were the wasm display and SD boot; both were closed in round 6 below (SD boot + gallery tile; framebuffer returns via `sbc_fb_render`, see the Pi 5 display note).

Round 6 (`test/sbc-n-pi5opt`): `sbc_boot_pi5_sd` boots a card like
the firmware (`config.txt` `[pi5]` sections, `kernel_2712.img`
first, `bcm2712-rpi-5-b.dtb` from the partition; worker
`os:'pi5-sd-file'` reuses `openCard`/`unitCard`, gateway uplink
included), and `web/boards.html` has the Pi 5 tile (counts now
ten boards). SD proof (`tools/wasm-smoke-pi5.mjs` `SBC_SD` mode on
`scripts/pi5-sd-fixture.sh`'s minimal 64 MiB FAT32 card carrying
the pinned `cache/pi5` kernel/initrd): `pi5#` on ttyAMA10,
`MODEL_Raspberry_Pi_5_Model_B_Rev_1.0`, `CPUS_4 A76_4 PAGE_16K`,
`PAR_OK`, reboot from the card → `REBOOT_OK`; 17.2 s wall,
1.33 G insns (post-reboot counter), 2341 JIT blocks, VmHWM
1776 MiB; `taskset -c 0-7` repeat: identical markers, 17.8 s,
1779 MiB. Restart peak fixed: `pi5_restart` frees the old RAM and
flushes the old JIT (its table slots are reused) before building
the new machine, as `nano_restart` does — isolated cell VmHWM
2080 → 1588 MiB (throttled 2115 → 1569 MiB), insns and blocks
unchanged (1.33 G post-reboot, 2261); the gateway cell has no
reboot and is unchanged (1301 → 1297 MiB normal, 1296 MiB
throttled; lease `192.168.4.2`, 9 sent / 10 received, gateway on
:5041 started inside the cell and stopped after). Still open: no
display in wasm (serial only, as native).

\* Pi 4 IPv6/HTTPS rows are proven with the **fixture guest**
(`scripts/pi4-gateway-fixture.sh`): IPv6-built-in kernel + OpenSSL/CA
initramfs. The stock firmware kernel has `CONFIG_IPV6=m` and ships no
modules, so those rows are ⏳ with the stock kernel/quickstart guest.
The Pi 3B+ (and Pi 3B) IPv6/HTTPS ✅\* rows (round 3) use the same
fixture guest on bcm2837 (`scripts/pi3v6-fixture.sh` stages the Pi 4
fixture kernel + gateway initramfs; the bcm2711_defconfig kernel's
built-in DWC2 + LAN78XX/LAN95XX drivers cover both Pi 3 NICs) — see
the IPv6 bullets under Board variants. The Pi 5 IPv6/HTTPS ✅\* rows
(round 7) use the same fixture kernel on bcm2712: its built-in
Cadence MACB + clk-rp1/pinctrl-rp1 + brcmstb PCIe drivers bind the
RP1 GEM natively (no kernel rebuild), with the gateway initramfs
repacked onto the debug UART by `scripts/pi5v6-fixture.sh`. Pi 3A+ has no native
`--net gateway` (clean CLI rejection: "this model has no Ethernet" —
its gateway path is the browser/wasm bridge only). Round 8
cell-proved that path in wasm with the same fixture guest and
gateway (`tools/wasm-smoke-pi3v6.mjs`): a 3B+ control passes SLAAC
over the bridge, but on 3A+ the fixture guest presents loopback
only — the model has no LAN device for `soc.net` to sit behind,
and the fixture kernel/initramfs has no brcmfmac/firmware to drive
its CYW43455 `wifi_net` — so no 3A+ IPv6/DNS64/NAT64/HTTPS leg
passes with this guest and the rows stay ⏳ (see the Pi 3A+ bullet
under Board variants). Zero 2 W has no NIC model at all (neither
net is created), so its IPv6 rows stay ⏳.
Other boards (Orange Pi 5/One/RV, Tinker Board, Jetson Nano/Orin,
VisionFive 2, ESP32-S31) boot in the browser and CLI; their gateway
rows are not yet wired/proven beyond the shared VirtualNet — see the
per-board docs. No ✅ above without a test or log behind it; the
gateway rows cite `scripts/pi4-gateway-net.txt` runs and
`tests/e2e/sbc-gateway.spec.js` (frontend) / `sbc_ipv6_test.go` (gateway).

## Boards

| Board | SoC | CPU | RAM (typical) | NIC model |
|---|---|---|---|---|
| Raspberry Pi 4B | BCM2711 | 4× Cortex-A72 | 1–8 GB (CLI `--ram-mb`) | GENET v5 + BCM54213 PHY |
| Raspberry Pi 3B+ | BCM2837 | 4× Cortex-A53 | 1 GB | LAN7515 hub + LAN7800 GbE (USB) |
| Raspberry Pi 3B / 3A+ / Zero 2 W | BCM2837 | 4× Cortex-A53 | 512 MB–1 GB | 3B: LAN9514 hub + LAN9500 100 Mb (USB); 3A+: CYW43455 Wi-Fi only (no Ethernet); Zero 2 W: no NIC modelled |
| Raspberry Pi 5 | BCM2712 + RP1 | 4× Cortex-A76 | 4–16 GB (CLI caps) | RP1 MAC/GEM via PCIe |
| Raspberry Pi 1 Model B+ / Zero / Zero W | BCM2835 | ARM1176JZF-S ×1 | 512 MB | none modelled (1B+ LAN9512 not yet) |

## Networking (VirtualNet)

- **Isolated (`--net local`)**: sbc-net 10.0.2.0/24 with local DHCP
  (10.0.2.15), DNS/NTP stubs, ARP/ICMP echo. No egress.
- **User-mode NAT (`--net nat`)**: guest TCP/UDP relayed through host
  sockets in-process (`sbc-net/src/nat.rs`), `--hostfwd` supported.
- **Gateway bridge (`--net gateway`, Pi 4/Pi 3/Pi 5 CLI; wasm `sbc_net_bridge`)**:
  `VirtualNet.bridge` answers nothing locally; raw Ethernet frames
  (ARP/IPv4/IPv6, incl. multicast) are encapsulated to the OpenHW
  unified gateway over WebSocket, one isolated room per boot. The
  gateway leases 192.168.4.x by DHCP, serves DNS at 192.168.4.1,
  answers RAs for a per-session `fd00:1x::/64` ULA with RDNSS,
  synthesizes DNS64 AAAA (64:ff9b::/96) and NAT64-translates
  TCP/UDP/ICMPv6 echo to the host network. Gateway-down falls back
  to the isolated local network (never a hang).
- **Limits**: egress/ingress queues capped at 512 frames and 4096 B
  per frame (`sbc-net`); gateway hub drops guest frames >16384 B at
  the socket read limit.

## Guest images (shipped bytes)

- **quickstart guest** (`scripts/quickstart.sh pi4b`): stock firmware
  kernel8.img + BusyBox initramfs via `mkinitramfs`. IPv6 absent
  (`CONFIG_IPV6=m`, no modules), BusyBox-internal TLS fails against
  ECDSA-only certificate chains.
- **Pi 3 IPv6 guest** (`scripts/pi3v6-fixture.sh`): stages the Pi 4
  gateway fixture kernel + initramfs (`cache/pi3v6/`) for bcm2837 —
  no separate Pi3 kernel build yet (see Board variants).
- **gateway guest** (`scripts/pi4-gateway-fixture.sh`): raspberrypi/linux
  rpi-6.18.y @ `7b0090ac…` built with `bcm2711_defconfig` + IPV6/BMP280/I2C
  built in; initramfs adds OpenSSL 3.3.7 + CA bundle (`httpsget`,
  validation on), a tiny SNTP client (`scripts/pi4-gateway-sntp.c`,
  guest clock otherwise starts at the epoch and TLS validation fails
  on dates), `udhcpc.script`, and an init that DHCPs, sets the clock,
  forces `accept_ra=1` and brings eth0 up for v4+v6.
- **Browser snapshot guest (rp4b)**: frozen snapshot bytes; has IIO
  sensor modules + guestbus helper, no OpenSSL — HTTPS from that
  guest is BusyBox-internal-TLS only (see Limitations).

## Board variants (Zero family / 3B)

Boot proofs per item (remaining inspection-only claims are marked so):

- **Pi 3B / 3B+**: exist (`bcm2837::Model::B3/B3Plus`, LAN9514+LAN9500 /
  LAN7515+LAN7800, 1 GB). Native `--net gateway` is wired in the Pi3
  CLI (serial_board `pump_gateway` hook) and **boot-proven on 3B**
  (gateway lease 192.168.4.2, ping 192.168.4.1 RC=0, `guest-pi3b.log`)
  **and on 3B+** (round-2 cell `scripts/pi3-gateway-net.txt`: stock
  arm64 `Image` + pi4-gateway initramfs, `--smp 1`; init waits for
  eth0 — USB enumeration race on Pi3 — then DHCP lease
  `192.168.4.18`, ping 192.168.4.1 RC=0 (2/2), `nslookup example.com`
  RC=0 via 192.168.4.1, `wget http://example.com/` RC=0 (577 B);
  1.424 G insns / 10.263 s virtual / 10.32 s wall, RSS peak 157568 KiB;
  repeated under `taskset -c 0-7` with the same markers:
  1.423 G insns / 9.954 s virtual / 10.01 s wall, RSS 158000 KiB; logs
  `out-d/pi3bp-gw1.log`, `out-d/pi3bp-gw2.log`).
  **IPv6 (round 3, fixture guest):** the Pi 4 gateway fixture kernel
  (6.18.67-v8+, `CONFIG_IPV6=y`) + gateway initramfs boots on
  bcm2837; cells are `scripts/pi3v6-{slaac,dns64,nat64,https}.txt`,
  fresh gateway :5041 per cell (room prefix fd00:10::/64), `--smp 1`.
  On 3B+: (a) SLAAC — lease 192.168.4.2, guest
  `fd00:10::5b:c0ff:fe00:301/64` from the RA, `ping6 fe80::1` and
  `ping6 fd00:10::1` RC=0 (2/2 each); 1.719 G insns / 22.441 s
  virtual / 22.52 s wall, RSS 166740 KiB, Ethernet 20 out/16 in/0
  dropped; `taskset -c 0-7` repeat: same markers, 1.719 G insns /
  22.253 s / 22.31 s, RSS 167460 KiB. (b) DNS64 — with
  resolv.conf at fd00:10::1, `nslookup api.github.com` (A-only name)
  returns the synthesized `64:ff9b::14cf:4955` (20.207.73.85),
  RC=0 (1.698 G insns / 17.539 s / 17.60 s, RSS 166048 KiB;
  throttled: same synth, 1.696 G / 17.104 s / 17.16 s, RSS 167028
  KiB). example.com now publishes a real AAAA, which DNS64 passes
  through unsynthesized (the A-only name is the synthesis proof).
  (c) NAT64 — `ping6 -c 2 64:ff9b::101:101` both echoes, RC=0
  (gateway fix c8358b0 holds on Pi 3), plus a direct TLS GET to
  the WKP address `[64:ff9b::14cf:4955]:443` (api.github.com):
  verify code 0, `HTTP/1.1 200 OK`, body 7994 B (1.825 G insns /
  23.359 s / 23.42 s, RSS 173412 KiB; throttled: both echoes +
  HTTP 200 again, 1.825 G / 23.299 s / 23.37 s, RSS 173796 KiB).
  (d) HTTPS — OpenSSL fixture stack: example.com over the default
  resolver (HTTPS_RC=0, verify 0, HTTP 200) and api.github.com
  with resolv.conf at the DNS64 resolver (synth AAAA shown,
  HTTPS6_RC=0, verify 0, HTTP 200); 1.925 G insns / 22.164 s /
  22.22 s, RSS 178764 KiB (throttled: 1.914 G / 19.288 s / 19.35 s,
  RSS 179080 KiB, same markers). Logs `out-d/pi3v6-*.log`.
  Guest-config notes, not engine bugs: HTTPS/NAT64 request bytes
  in serial scripts need octal CRLF (`printf '%b'`) because the
  script runner's unescape turns a literal `\n` into CR, and
  s_client needs stdin held open (`{ cat req; sleep 5; } |`) or it
  exits on EOF before the HTTP response — both are script-side
  workarounds in `scripts/pi3v6-*.txt`, no emulator change.
  (Round-3 cells ran on a release binary built at ancestor
  `f64b2a0` — a fresh build was impossible under the round's
  tmpfs/disk quotas; the diff to this branch head touches only
  Pi 1 code and docs, so the Pi 3/net paths exercised are
  identical.)
  A Pi3-specific kernel build was not produced (the Pi 4 fixture
  kernel boots on bcm2837 as-is; a clone+build needs several GB
  and the host had 1.3 GB free in round 3) — what's still owed is
  a bcm2837-defconfig fixture verified at `--smp 4`/KMS and on
  the stock-kernel path (still `CONFIG_IPV6=m`).
  **Pi 3B IPv6 (same fixture kernel, LAN9500 via smsc95xx):**
  SLAAC pair passes (lease 192.168.4.2,
  `fd00:10::5b:c0ff:fe00:301/64`, ping6 fe80::1 and fd00:10::1
  RC=0; normal 1.674 G insns / 21.002 s / 21.06 s wall, RSS
  166428 KiB; throttled 1.663 G / 17.997 s / 18.05 s, RSS 166296
  KiB). DNS64 synthesis passes as a pair (`64:ff9b::14cf:4955`,
  RC=0; normal 1.655 G / 16.333 s / 16.40 s, RSS 165264 KiB;
  throttled 1.655 G / 16.441 s / 16.51 s, RSS 166064 KiB). NAT64
  ICMP passes both echoes on both attempts (`64:ff9b::101:101`
  seq=0/1, P6NAT_RC=0). **Round 4: the direct-WKP TCP/TLS leg that
  wedged in round 3 is localized and fixed.** Reproduced first on a
  fresh binary built from this tree at `3b300cb` (sha256 843b0bc7…;
  `--timeout 120`: 23 out / 38 in / 0 dropped, 2.121 G insns /
  120.001 s virtual, RSS 170256 KiB, host timeout at DONE4), then
  traced with a decoded `SBC_NET_LOG` frame log (bridge mode logged
  nothing before): the SYN/ACK/ClientHello exchange completes, the
  gateway's data frames arrive intact at the emulator — two 1534 B
  IPv6 segments (plen 1480, pay 1460), a 247 B segment and FIN — but
  the guest ACK never advances past the server ISN+1, and its eth0
  counters show rx_errors=2, rx_packets stuck. Root cause: NAT64
  translates IPv4 MSS-1460 segments verbatim into IPv6, emitting
  1520-byte IP packets (over the 1500 link MTU); their smsc95xx RX
  status size (frame 1534 + FCS 4 + COE 2 = 1540) exceeds Linux
  `smsc95xx_rx_fixup`'s `ETH_FRAME_LEN + 12` (1530) cap, which
  returns 0 and discards the rest of the turbo URB batch — the
  247 B segment and FIN behind the oversized frames die with them.
  IPv4 HTTPS frames (≤1514 B) pass under the cap, and the 3B+'s
  lan78xx driver has no such cap, matching the round-3 pattern.
  Fix (`ffc36d7`, emu-core smsc95xx): at `receive()`, TCP frames
  over the 1524 B driver-acceptable maximum are re-segmented into
  link-MTU segments (seq/flags/lengths/checksums recomputed); other
  oversized frames are dropped singly instead of poisoning the
  batch. Regression tests in `emu-core/src/smsc95xx.rs`
  (`oversized_ipv6_tcp_frame_is_segmented_for_the_guest_driver`,
  `oversized_ipv4_tcp_frame_is_segmented_and_oversized_non_tcp_dropped_singly`)
  reproduce the 1534 B pattern and walk the packed transfer as the
  driver does. Proven on a fresh binary (sha256 6b3b7f88…, tree
  `ffc36d7`): direct-WKP TLS passes (NAT64TCP_RC=0, Verify 0,
  HTTP 200; normal 1.781 G insns / 22.380 s virtual / 22.47 s wall,
  RSS 171444 KiB, 36 out / 44 in / 0 dropped; throttled
  (`taskset -c 0-7`) 1.781 G / 22.224 s / 22.30 s, RSS 172408 KiB,
  same markers; traced run: guest ACKs advance +1440/+20 per
  segmented piece). The 3B DNS64+NAT64 ✅\* no longer rests on the
  ICMP leg alone (the asterisk stays for the fixture-kernel caveat
  above). HTTPS re-run on 3B (fresh binary) passes as a pair
  (HTTPS_RC=0 / HTTPS6_RC=0, verify 0, HTTP 200 both legs; normal
  1.881 G / 21.028 s / 21.11 s, RSS 177096 KiB; throttled 1.873 G /
  18.976 s / 19.05 s, RSS 177684 KiB) — no IPv4 regression; note the
  https cell's DNS64-resolver leg still completes over IPv4 fallback
  (gateway log shows only v6 DNS frames, no v6 TCP in that cell):
  guest/OpenSSL address selection, not the wedge — the nat64 cell's
  direct-WKP leg is the v6-TCP proof. Logs
  `out-d/pi3v6-3b-nat64-h*.log`, `out-d/pi3v6-3b-https-h*.log`
  (round-4), `out-d/pi3v6-3b-*.log` (round 3). Pi 3A+ native
  `--net gateway` is rejected cleanly ("--net gateway needs a
  Pi 3B/3B+ (this model has no Ethernet)", exit 1, no boot), so
  no 3A+ IPv6 cell was possible natively; Zero 2 W has no NIC
  model (rows stay ⏳ above).
- **Pi 3A+ IPv6 in wasm (round 8, fixture guest, browser bridge):**
  `tools/wasm-smoke-pi3v6.mjs` (the Pi 5 gateway pattern on
  `sbc_boot_pi3`, model index 2 = 3A+, `sbc_net_mode(7)` before boot
  as `web/worker.js` does for `pi3-*`; gateway built from the
  `wt-sbc-gw` tree @ d6ea1a7 on :5041, fresh per cell and
  stopped+verified after). **No leg passes, and the reason is the
  modelled NIC, not the wasm pump:** the 3A+ has no Ethernet in the
  model (`usb_tree` gives it the keyboard only; `connect_network`
  creates `soc.net` only when the USB tree has a LAN device — 3B
  LAN9500, 3B+ LAN7800), so its only network is `wifi_net` behind
  the CYW43455 — which this fixture cannot drive (zero `brcmf`
  strings in `cache/pi3v6/Image`: no brcmfmac built in; the
  initramfs carries no firmware/modules and its init DHCPs `eth0`
  only). Diag cell: `Machine model: Raspberry Pi 3 Model A Plus
  Rev 1.0`, shell reached, `/sys/class/net` = `lo` only
  (`ifconfig -a` loopback only, `::1/128` host-scope), no
  `/tmp/lease`, gateway frames sent 0 / received 3 (normal
  1.81 G insns / 22.28 s virtual / 22.4 s wall, Node VmHWM
  1700 MiB, 3747 JIT blocks). Legs on the same fixture, all with
  0 frames sent: SLAAC — `ifconfig: eth0: error fetching
  interface information: Device not found`, `P6LL_RC=1`,
  `P6ULA_RC=1` (normal 1.83 G / 30.50 s / 30.5 s, VmHWM 1729 MiB;
  throttled (`taskset -c 0-7`) identical markers, 1.83 G /
  30.66 s / 30.7 s, VmHWM 1728 MiB); DNS64 — `nslookup: can't
  connect to remote host: Network unreachable`, `NS6SYN_RC=1`
  (1.82 G / 30.71 s / 30.7 s, VmHWM 1704 MiB); NAT64 —
  `P6NAT_RC=1`, DNS64 `NS6_RC=1`, direct-WKP TLS `NAT64TCP_RC=1`
  (1.93 G / 37.79 s / 40.6 s, VmHWM 2172 MiB); HTTPS —
  `HTTPS_RC=1`, `HTTPS6_RC=1` (2.02 G / 40.95 s / 42.9 s, VmHWM
  2917 MiB). Logs `out/sbc-t-3a6-*.log`. Positive control, same
  harness+fixture+gateway on 3B+ (LAN7800 on `soc.net`): lease
  `192.168.4.2`, guest ULA `fd00:4::5b:c0ff:fe00:301/64` (this
  gateway build's fresh-instance prefix — the native rounds got
  fd00:10::/64 from their gateway build; the harness discovers the
  prefix from the guest), `ping6 fe80::1` and `ping6 fd00:4::1`
  both RC=0, 21 sent / 16 received (normal 1.86 G / 20.28 s /
  20.3 s, VmHWM 2500 MiB; throttled (`taskset -c 0-7`): same ULA
  configured on eth0 and both ping6 RC=0, 1.87 G / 21.93 s /
  21.9 s, VmHWM 2472 MiB, 16 sent / 12 received — the v4 lease
  line was not captured in either throttled attempt (the guest's
  udhcpc had not bound by the dumps while RA/SLAAC completed; a
  first throttled attempt at 1.89 G / 26.81 s / 26.8 s, VmHWM
  2527 MiB shows the same in-guest SLAAC evidence) — logs
  `out/sbc-t-3bp-slaac2.log`, `out/sbc-t-3bp-slaac2-t.log`,
  `out/sbc-t-3bp-slaac2-t2.log`). So `sbc_run`'s Pi3 arm (pumps both
  `soc.net` and `wifi_net`) and the bridge are proven in wasm;
  what 3A+ IPv6 still needs is a guest that can use its modelled
  Wi-Fi (brcmfmac + CYW43455 firmware + station join — the Pi OS
  SD guest brings up `wlan0`/`hci0`, see
  docs/raspberry-pi-3.md) — a 3A+-specific fixture was not
  attempted in round 8. Rows stay ⏳.
- **Pi 5 IPv6 (round 7, same fixture kernel on bcm2712):** the Pi 4
  IPv6 fixture kernel (`cache/pi4-gateway/Image`) boots unmodified
  on `--board pi5` with the stock `bcm2712-rpi-5-b.dtb`: `strings`
  evidence for the RP1 path — `drivers/net/ethernet/cadence/macb_main.c`
  (+ `cdns,macb` compat), `drivers/clk/clk-rp1.c`
  (`raspberrypi,rp1-clocks`), `raspberrypi,rp1-gem`, `pinctrl-rp1`,
  brcmstb PCIe — so the RP1 GEM binds as eth0 with no kernel rebuild;
  the only guest adaptation is the gateway initramfs repacked onto
  the debug UART (ttyAMA10 instead of the Pi 4's ttyAMA0,
  `scripts/pi5v6-fixture.sh`). Fresh gateway :5041 per cell (room
  fd00:10::/64), gateway binary built from the `wt-sbc-gw` tree
  @ 086c56d, stopped and port-verified-free after each cell.
  (a) SLAAC — guest `fd00:10::2ecf:67ff:fe00:5/64` + link-local on
  eth0, `ping6 -c 2 fe80::1` and `ping6 -c 2 fd00:10::1` both RC=0
  (normal 1.698 G / 18.735 s / 18.84 s, RSS 195996 KiB; throttled
  (`taskset -c 0-7`) 1.699 G / 21.547 s / 21.64 s, RSS 196588 KiB;
  RP1 Ethernet 20 sent / 15 received).
  (b) DNS64 — `nslookup example.com` via fd00:10::1 RC=0; A-only
  `api.github.com` synthesized as `64:ff9b::14cf:4955`, RC=0 (normal
  1.696 G / 17.027 s / 17.10 s, RSS 195000 KiB; throttled 1.696 G /
  16.363 s / 16.45 s, RSS 194968 KiB).
  (c) NAT64 — `ping6 -c 2 64:ff9b::101:101` both echoes RC=0;
  direct-WKP TLS to `[64:ff9b::14cf:4955]:443` (SNI api.github.com):
  NAT64TCP_RC=0, Verify return code 0, `HTTP/1.1 200 OK`, 7990 B
  body (normal 1.801 G / 19.619 s / 19.70 s, RSS 203004 KiB;
  throttled 1.802 G / 22.795 s / 22.87 s, RSS 203108 KiB, same
  markers, 7994 B).
  (d) HTTPS — both legs RC=0: v4 `example.com` by name and v6
  DNS64-resolver `api.github.com` by name, Verify 0 + HTTP 200 on
  both (normal 1.904 G / 15.427 s / 15.52 s, RSS 211628 KiB;
  throttled 1.904 G / 15.439 s / 15.53 s, RSS 213124 KiB). Unlike
  the Pi 3B https cell, the Pi 5 https cell's DNS64 leg completes
  with the synthesized AAAA (the nat64 cell's direct-WKP leg is the
  unambiguous v6-TCP proof either way). Scripts
  `scripts/pi5v6-{slaac,dns64,nat64,https}.txt`; logs in the round-7
  worker-P cell dir.
- **Zero 2 W**: exists (`Model::Zero2W`, 512 MB, **no Ethernet** — USB
  keyboard only; CYW43436 Wi-Fi not modelled — `Model::wireless()`
  is false for Zero2W by design and, with no LAN device in its USB
  tree, `connect_network` creates neither `soc.net` nor `wifi_net`,
  so no guest can have a NIC on it), so no DHCP/gateway proof is
  possible for it; **boot proven**: shell, USB enumeration,
  GPIO529 export+value=1 (`guest-zero2w.log`). `--net gateway` is
  rejected with a clear error on this model. **Wasm boot-only
  verdict (round 8):** `tools/wasm-smoke-pi3v6.mjs` model 3 (the
  pi3v6 fixture guest, bridge mode 7 against a fresh :5041
  gateway): `Machine model: Raspberry Pi Zero 2 W Rev 1.0`, shell
  reached, `/sys/class/net` = `lo` only (`ifconfig -a` loopback
  only, `::1/128` host-scope), no `/tmp/lease`, gateway frames
  sent 0 / received 0 even with the bridge selected — there is no
  network for the pump to pump (normal 1.72 G insns / 22.64 s
  virtual / 23.5 s wall, Node VmHWM 1695 MiB; throttled
  (`taskset -c 0-7`) identical markers, 1.72 G / 22.65 s /
  23.4 s, VmHWM 1701 MiB — log
  `out/sbc-t-zero2w-diag1.log`). Modelling the CYW43436 was not
  attempted in round 8; the Zero 2 W networking rows stay —/⏳.
- **Low-RAM guest**: Pi 4 at `--ram-mb 512` completes the full
  regression guest (DHCP/DNS/HTTP/ping/download loop, exit 0);
  emulator process VmRSS measured 159 MB mid-run (guest RAM pages
  are demand-faulted), gateway 31 MB under the same load.
- **Pi 1 Model B+ / Zero / Zero W (v1)**: **implemented**
  (`bcm2837/src/pi1.rs`, `Machine2835` inside the `bcm2837` crate —
  no separate bcm2835 crate; `arm-a32` with the `ARM1176JZF_S`
  preset, ARMv6 CP15/SETEND handling). CLI: `sbc-emu run
  --board pi1b --model zero|zerow|1b+ --kernel <ARMv6 zImage>
  [--initrd FILE] [--net none] [--sd IMAGE [--sd-persist]]` —
  direct kernel+initrd boot to the PL011 busybox shell (`--sd`
  attaches media to the sdhost controller, PIO only, copy-on-write
  or `--sd-persist`; `--sd` alone boots firmware-style from the
  card's `config.txt`/`cmdline.txt` — see ‡ above). Whole-machine
  snapshots (`--snapshot`/`--restore`, script `save`) are supported
  (round 8; refused with a `--sd-persist` card). Boot-proven
  on all three models: correct `/proc/device-tree/model`, `uname`
  armv6l, GPIO export gpio529 → VAL=1. `--net local|nat|gateway`
  are rejected cleanly (exit 1, explanatory message): no NIC is
  modelled on these boards. The original scoping survey (risks
  that shaped the implementation) is
  [docs/zero-v1-scoping.md](docs/zero-v1-scoping.md).
- **Frontend**: merged single RPi 4B board is implemented —
  canonical `openhw-rp4a` with right-click Engine selector
  (pyodide default / unkernel / sbc-emu); legacy `openhw-rp4b`
  types resolve to sbc-emu (migration shim in
  `resolveBoardEngineRequest`). Proven by `rp4-selector.spec.js`
  (both engines boot from the one board type) and the updated
  pi-engine-selector legacy cell. Palette *tile* unification is
  **done** (frontend `c991ef5b` selector + single visible RPi 4B tile):
  builtin tiles are built locally from emulator manifests, not served
  by the :5000 backend (the backend sync only injects non-builtin user
  components and cannot create duplicate builtin tiles); the legacy
  `openhw-rp4b` tile is hidden like legacy `pi4`, its registry entry
  retained so saved projects resolve through the shim. The Pi3
  sbc-emu frontend board shipped with its snapshot + runner variant
  (`pi3-sbc.spec.js` PASS). Remaining frontend-owned items: the
  canonical rp4a tile's default engine stays pyodide (flipping it to
  sbc-emu would break the selector specs above), and the RP4A manifest
  label/tooltip wording lives in the emulator tree.

## Known limitations / remaining work

- Native `--net gateway` is proven on Pi 4, Pi 3B, Pi 3B+ (cells
  above) and **Pi 5** (round-2 cell `scripts/pi5-gateway-net.txt`:
  direct boot, stock `kernel_2712.img` + `bcm2712-rpi-5-b.dtb` +
  mkinitramfs busybox, `--net gateway` on the RP1 GEM; DHCP lease
  `192.168.4.50/24` via 192.168.4.1, ping gateway RC=0 (3/3),
  `nslookup` RC=0, `wget http://example.com/` RC=0; RP1 Ethernet
  16 frames sent / 16 received with the local VirtualNet answering
  0 — all traffic bridged; 1.372 G insns / 6.325 s virtual / 6.38 s
  wall, RSS peak 130004 KiB; `taskset -c 0-7` repeat: lease
  `192.168.4.66`, same markers, 1.371 G insns / 6.193 s virtual /
  6.25 s wall, RSS 130364 KiB; logs `out-d/pi5-gw1.log`,
  `out-d/pi5-gw2.log`). `--net gateway` and `--net lockstep` are
  mutually exclusive (one `--net` value; bad values rejected before
  boot). Other boards use the wasm/browser bridge (Pi3/Pi4) or not
  yet. Zero 2 W and Pi 1 /
  Zero / Zero W have no NIC model (Pi 1 CLI rejects `--net *`
  cleanly; the 1B+'s USB LAN9512 is not modelled yet).
- Guest IPv6 global (non-ULA/WKP) destinations are not routed: there
  is no IPv6 upstream in the gateway VN; WKP-via-NAT64 is the egress.
- NAT64 ICMP echo-to-WKP second-echo loss (1/2 replies in a 2-ping
  burst): **fixed gateway-side in `c8358b0` and engine-re-proven
  round 2** (`scripts/pi4-nat64-net.txt`, Pi 4 fixture guest,
  fresh gateway :5041): guest SLAAC `fd00:15::5bc0:fffe:1/64` from
  the gateway RA, `ping6 -c 2 64:ff9b::101:101` → replies seq=0 and
  seq=1, `2 packets received, 0% packet loss`, `P6NAT_RC=0`
  (1.602 G insns / 6.369 s virtual / 6.47 s wall, RSS 165720 KiB;
  `taskset -c 0-7` repeat: SLAAC `fd00:16::…`, both echoes again,
  1.602 G insns / 6.104 s virtual / 6.17 s wall, RSS 166288 KiB;
  logs `out-d/pi4-nat64-1.log`, `out-d/pi4-nat64-2.log`). This is
  the Pi 4 matrix row's DNS64/NAT64 ✅\* evidence for the ICMP leg.
  Round 3 re-proves both WKP echoes on Pi 3B+ and Pi 3B with the
  fixture kernel (see Board variants), so the Pi 3 rows' DNS64/
  NAT64 ✅\* no longer rests on the round-2 stock-kernel cell
  (`CONFIG_IPV6=m`). Round-3 counterpoint on the 3B — the NAT64
  **TCP** leg (direct TLS to a WKP address) wedged deterministically
  there — is **fixed in round 4**: NAT64's verbatim MSS translation
  emits 1534-byte IPv6 frames whose smsc95xx RX status size (1540)
  exceeds the guest driver's 1530 cap, discarding the whole RX
  batch; the smsc95xx model now segments oversized TCP frames to
  the link MTU at `receive()` (see Board variants for the trace,
  root cause and fresh normal+throttled cell numbers). NAT64 TCP
  is proven on 3B as well as 3B+.
- BME280 pressure "172.216" readback: **not a model scaling bug**
  (resolved). The model's compensation is identical to Linux
  `bmp280_compensate_press`; the readback value equals
  press(adc=0) at 21.5 °C (172215.5 Pa), i.e. the ADC saturated
  because Pa (101325) was passed to the hPa `set_sensor` API,
  storing an unreachable 10_132_500 Pa. With the hPa contract
  honoured the channel round-trips exactly (unit-tested against
  an independently transcribed Linux formula). Temp/humidity were
  exact throughout. See `bcm2711/src/i2c.rs` tests
  `bme280_linux_driver_round_trip` /
  `bme280_unreachable_pressure_saturates_at_adc_zero`.
- Pyodide `rp4a` has no NIC/socket surface; parity would need a
  userspace TCP/IP stack in the page (see gateway-bridge history).

## Build and test pointers

```sh
cargo test -p sbc-net -p bcm2711 -p sbc-emu   # engine + CLI suites
cargo check --target wasm32-unknown-unknown -p sbc-emu-wasm
sh scripts/pi4-gateway-fixture.sh             # shipped gateway guest
sbc-emu run --kernel cache/pi4-gateway/Image \
  --initrd cache/pi4-gateway/initramfs-gateway.cpio \
  --net gateway --script scripts/pi4-gateway-net.txt
```

## Version / mirror info

- Engine branch `test/sbc-internet` (local, unpushed — engine push is
  auth-blocked upstream; rounds 1–5 merged here: Pi 1 boots/hardening,
  Pi3B+/Pi5 gateway cells, Pi5 wasm, Pi3 IPv6, smsc95xx NAT64-TCP fix,
  snap_skips repair). Gateway `test/sbc-internet` likewise local
  (NAT64 ICMP + MSS-clamp fixes merged; the sperte checkout's
  `openhw-unified-gateway/` copy is a stale untracked snapshot — the
  `wt-sbc-gw` tree is the source of truth).
- Browser wasm mirrors (frontend): `src/engines/sbc-emu/sbc-emu.wasm`
  and `public/vendor/board-engines/sbc-emu/sbc-emu.wasm` are
  byte-identical; sha256 is recorded in the frontend
  `src/engines/sbc-emu/README.md` table.
