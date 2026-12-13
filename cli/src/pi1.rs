//! Raspberry Pi 1 / Zero / Zero W (BCM2835) adapter: direct ARM Linux
//! kernel + initramfs boot to the PL011 serial console (ttyAMA0), as on
//! real hardware. No Ethernet device is modelled on these boards, so
//! `--net gateway` (and nat/local) are rejected cleanly; `--net none`
//! is the only network mode. See docs/zero-v1-scoping.md.
//!
//! `--sd IMAGE` attaches a disk image to the sdhost controller
//! (copy-on-write, or write-through with `--sd-persist`, exactly as on
//! Pi 3): the guest kernel then enumerates the card as mmcblk0 and
//! reads/writes it through the sdhost PIO path (no DMA channel is
//! modelled, so the driver logs its PIO fallback). With `--sd` and no
//! `--kernel` the boot is firmware-style, as on Pi 3/Pi 4: the card's
//! boot partition is read as the model's firmware reads it
//! (`config.txt` with its `[pi0]`/`[pi0w]`/`[pi1]` sections, the kernel
//! defaulting to `kernel.img`, `cmdline.txt`, the `initramfs` line)
//! and that kernel+initrd boots on the generated DT (the card's own
//! `.dtb` is not consulted). With `--kernel` the boot stays direct.
//! Snapshots are whole-machine (`--snapshot`/`--restore`, script `save`):
//! refused while the card is `--sd-persist`, whose writes live in the
//! image a snapshot cannot bring back.
use crate::{arg, serial_board::{self, RunConfig, SerialBoard}, vnc::Screen};
use bcm2837::pi1::{boot_linux, read_sd_boot, Machine2835, Model2835, DEFAULT_CMDLINE};
use sbc_machine::Machine as HostMachine;
use std::process::ExitCode;

impl SerialBoard for Machine2835 {
    fn host(&mut self) -> HostMachine<'_> { HostMachine::Pi1(self) }
    fn now(&self) -> u64 { self.now }
    fn instret(&self) -> u64 { Machine2835::instret(self) }
    fn report(&self, tag: &str) {
        eprintln!(
            "[{tag}] pc={:#x} insns={} virtual={:.3}s irqs={} exceptions={}",
            self.cpus[0].r[15], self.instret(), self.now as f64 / 1e9, self.irqs, self.exceptions
        );
        eprintln!("[{tag}] network: none modelled on BCM2835 boards");
        if self.soc.sd.reads + self.soc.sd.writes > 0 {
            eprintln!("[{tag}] SD card: {} reads, {} writes", self.soc.sd.reads, self.soc.sd.writes);
        }
    }
    fn save(&self) -> Result<Vec<u8>, String> { Machine2835::save(self) }
    fn restore(&mut self, file: &[u8]) -> Result<(), String> { Machine2835::restore(self, file) }
    fn screen(&mut self) -> Option<&mut dyn Screen> { Some(self) }
}

impl Screen for Machine2835 {
    fn shown_size(&self) -> Option<(u32, u32)> { None }
    fn display_size(&self) -> (u32, u32) { (0, 0) }
    fn render(&self, _out: &mut Vec<u8>) -> Option<(u32, u32)> { None }
    fn name(&self) -> &'static str { "sbc-emu: Raspberry Pi 1" }
    // the USB keyboard on the DWC2 root port (the script `type` command and
    // VNC keystrokes land here; there is no tablet on this machine)
    fn key(&mut self, usage: u8, down: bool) { self.soc.devs.kbd.key(usage, down); self.soc.dirty = true; }
    fn type_byte(&mut self, b: u8) { self.soc.devs.kbd.type_byte(b); self.soc.dirty = true; }
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    match execute(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[pi1] {e}");
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[String]) -> Result<(), String> {
    serial_board::validate_options(args, &["--model", "--net", "--sd", "--restore", "--snapshot"])?;
    let model = arg(args, "--model").map_or(Ok(Model2835::ZeroW), Model2835::parse)?;
    // No NIC is modelled on BCM2835 boards (Zero/Zero W have none; the
    // 1B+'s USB LAN9512 is a later milestone). Gateway mode is rejected
    // cleanly, like Zero 2 W on the Pi 3 adapter.
    let net = arg(args, "--net").unwrap_or("none");
    match net {
        "none" => {}
        "gateway" | "gateway:" | _ if net.starts_with("gateway") => {
            return Err("--net gateway: BCM2835 boards have no Ethernet model (Zero/Zero W/Pi 1) — use --net none".into());
        }
        other => {
            return Err(format!("--net {other}: no network device on BCM2835 boards (use --net none)"));
        }
    }
    let ram = serial_board::ram_bytes(args, model.ram_mb())?;
    if !(64 << 20..=512 << 20).contains(&ram) { return Err("--ram-mb: 64 to 512 (the BCM2835 addresses 512 MiB)".into()); }
    let read = |path: &str| std::fs::read(path).map_err(|e| format!("{path}: {e}"));
    let kernel = arg(args, "--kernel").map(read).transpose()?;
    let initrd = arg(args, "--initrd").map(read).transpose()?;
    let append = arg(args, "--append").map(str::to_string);
    if kernel.is_none() && arg(args, "--sd").is_none() {
        return Err("--kernel ARMv6 zImage or --sd IMAGE (firmware-style boot: config.txt/cmdline.txt from the card) is required".into());
    }
    // The card survives guest reboots (one disk shared by the successive
    // machines, as on Pi 3): copy-on-write unless --sd-persist.
    let persist = args.iter().any(|a| a == "--sd-persist");
    let disk = arg(args, "--sd")
        .map(|path| crate::disk::SharedDisk::open(path, persist).map_err(|e| format!("{path}: {e}")))
        .transpose()?;
    let config = RunConfig::from_args("pi1", args)?;
    let announced = std::cell::Cell::new(false);
    let make_machine = move || -> Result<Machine2835, String> {
        let mut m = Machine2835::new(model, ram);
        if let Some(d) = disk.clone() { m.soc.sd = bcm2837::sdhost::Sdhost::new(Some(Box::new(d))); }
        // SBC_SD_TRACE=1: the SD host's commands and data on stderr; SBC_USB_TRACE=1: USB transfers.
        m.soc.sd.trace = std::env::var("SBC_SD_TRACE").is_ok_and(|v| v == "1");
        m.soc.usb.trace = std::env::var("SBC_USB_TRACE").is_ok_and(|v| v == "1");
        let (k, i, cmdline) = match (&kernel, disk.clone()) {
            (Some(k), _) => (k.clone(), initrd.clone(), append.clone().unwrap_or_else(|| DEFAULT_CMDLINE.to_string())),
            (None, Some(mut d)) => {
                let b = read_sd_boot(&mut d, model)?;
                if !announced.get() { for n in &b.notes { eprintln!("[pi1] firmware: {n}"); } }
                (b.kernel, b.initramfs, append.clone().unwrap_or(b.cmdline))
            }
            (None, None) => return Err("nothing to boot".into()),
        };
        if !announced.replace(true) {
            eprintln!(
                "[pi1] {} (BCM2835): 1x ARM1176JZF-S, {} MiB RAM ({} MiB for Linux), PL011 serial console, GPIO, I2C/SPI, {}, DWC2 USB (keyboard), no Ethernet",
                model.name(), ram >> 20, m.soc.arm_ram >> 20,
                if disk.is_some() { "SD host with card (PIO, no DMA channel)" } else { "SD host (no card)" }
            );
        }
        boot_linux(&mut m, &k, i.as_deref(), &cmdline)?;
        Ok(m)
    };
    serial_board::run(config, make_machine)
}
