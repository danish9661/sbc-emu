//! Raspberry Pi 1 / Zero / Zero W machine (BCM2835): one ARM1176JZF-S core
//! (`arm-a32` with the ARM1176 preset), the BCM2835 peripheral window at
//! phys `0x2000_0000`, and the shared BCM2835-family blocks (ARMINT
//! controller, PL011, aux mini-UART, mailbox, SDHOST, GPIO, BSC I2C, DWC2)
//! reused from the Pi 3/Pi 4 crates. No Ethernet hardware exists on these
//! boards (Pi 1 B+ has a USB LAN9512; not modelled in this first milestone),
//! no display pipeline: the serial console is the PL011 (ttyAMA0), as on
//! real hardware. See `docs/zero-v1-scoping.md` for the scoping survey.

use crate::intc::ArmCtrl;
use crate::machine::CoreState;
use crate::sdhost::Sdhost;
use arm_a32::model::ARM1176JZF_S;
use arm_a32::Cpu;
use bcm2711::dwc2::Dwc2;
use bcm2711::gpio::Gpio;
use bcm2711::i2c::I2c;
use bcm2711::mailbox::Mailbox;
use bcm2711::spi::Spi;
use bcm2711::periph::{AuxUart, Pm, SysTimer};
use emu_core::usb::Devices;
use emu_core::usb_hub::UsbTree;
use emu_core::{Bus, Core, Fault, Stop, Trap};
use peripherals::pl011::Pl011;

pub const PERIPH: u64 = 0x2000_0000;
const ARMCTRL: u64 = 0x2000_b200;
const MBOX: u64 = 0x2000_b880;
const SYSTIMER: u64 = 0x2000_3000;
const PM: u64 = 0x2010_0000;
const RNG: u64 = 0x2010_4000;
const GPIO: u64 = 0x2020_0000;
const UART0: u64 = 0x2020_1000;
const SDHOST: u64 = 0x2020_2000;
const THERMAL: u64 = 0x2021_2000;
const AUX: u64 = 0x2021_5000;
// SPI0/BSC0/BSC1 physical addresses: vendor bus addresses are
// 0x7e20_4000 / 0x7e20_5000 / 0x7e80_4000; phys = bus - 0x7e00_0000 +
// 0x2000_0000 (the soc `ranges` translation), i.e. bus - 0x5e00_0000.
// The previous constants (0x2040_0000 / 0x2050_0000 / 0x2050_4000) were
// digit-shifted (they decode bus 0x7e40_0000 / 0x7e50_0000 /
// 0x7e50_4000) and never matched the DT-translated addresses; the
// blocks are idle during direct boot, so the mismatch went unnoticed.
const SPI0: u64 = 0x2020_4000;
const BSC0: u64 = 0x2020_5000;
const BSC1: u64 = 0x2080_4000;
const USB: u64 = 0x2098_0000;

// GPU interrupt numbers (banks 1/2 of the ARMINT controller), the values
// the vendor device tree of the BCM2835 uses (and the Pi 3 tree proves
// for the shared blocks): USB 9, BSC shared 53, SDHOST 56, PL011 57,
// AUX 29, GPIO banks 49..51, RNG 61, SPI0 54.
const IRQ_USB: usize = 9;
const IRQ_SPI0: usize = 54;
const IRQ_AUX: usize = 29;
const IRQ_I2C: usize = 53;
const IRQ_SDHOST: usize = 56;
const IRQ_UART0: usize = 57;
const IRQ_GPIO0: usize = 49;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Model2835 {
    Zero,
    #[default]
    ZeroW,
    Pi1BPlus,
}

impl Model2835 {
    pub const ALL: [Model2835; 3] = [Model2835::Zero, Model2835::ZeroW, Model2835::Pi1BPlus];
    pub fn id(self) -> &'static str {
        match self { Model2835::Zero => "zero", Model2835::ZeroW => "zerow", Model2835::Pi1BPlus => "1b+" }
    }
    pub fn parse(s: &str) -> Result<Model2835, String> {
        Model2835::ALL.into_iter().find(|m| m.id() == s)
            .ok_or_else(|| format!("--model {s}: one of zero, zerow, 1b+"))
    }
    pub fn name(self) -> &'static str {
        match self {
            Model2835::Zero => "Raspberry Pi Zero",
            Model2835::ZeroW => "Raspberry Pi Zero W",
            Model2835::Pi1BPlus => "Raspberry Pi Model B Plus Rev 1.2",
        }
    }
    pub fn ram_mb(self) -> usize { 512 }
    pub fn gpu_mb(self) -> usize { 64 }
    /// Mailbox property-tag board revision (firmware getBoardRevision).
    /// Values are the widely published Pi revision codes for these boards.
    pub fn revision(self) -> u32 {
        match self {
            Model2835::Zero => 0x900092,
            Model2835::ZeroW => 0x900093,
            Model2835::Pi1BPlus => 0x900021,
        }
    }
    /// The firmware's model filters in `config.txt` for this board (the named
    /// sections of Raspberry Pi's config.txt documentation). The `board-type=`
    /// filters the firmware also accepts are deliberately not listed: the
    /// named sections cover the documented spellings without inventing a
    /// board-type value per model.
    pub fn config_sections(self) -> &'static [&'static str] {
        match self {
            // [pi0] also sees what [pi0w] says on a Zero W (as on the Zero 2 W)
            Model2835::Zero => &["pi0"],
            Model2835::ZeroW => &["pi0", "pi0w"],
            Model2835::Pi1BPlus => &["pi1"],
        }
    }
    /// How this board's firmware reads `config.txt` and `cmdline.txt`: serial0
    /// is the PL011 (`ttyAMA0`), serial1 the AUX mini UART as the vendor tree
    /// numbers it (`ttyS1`; our reduced tree has no AUX node, so `console=serial1`
    /// names a console the guest cannot open — the direct-boot default uses
    /// ttyAMA0). The BCM2835 has no 64-bit kernel path: its firmware loads the
    /// 32-bit `kernel.img` by default (`kernel32_default`), and there is no vc4
    /// KMS pipeline or firmware audio service in this machine's tree.
    pub fn firmware(self) -> bcm2711::boot::Firmware<'static> {
        bcm2711::boot::Firmware { sections: self.config_sections(), arm64_default: false, kernel32_default: true, serial0: "ttyAMA0", serial1: "ttyS1", kms: false, composite: false, audio: false, kernels: &["kernel.img"] }
    }
}

pub struct Soc2835 {
    pub ram: Vec<u8>,
    pub arm_ram: u64,
    pub armctrl: ArmCtrl,
    pub uart: Pl011,
    pub aux: AuxUart,
    pub mbox: Mailbox,
    pub sd: Sdhost,
    pub gpio: Gpio,
    pub i2c0: I2c,
    pub i2c1: I2c,
    pub usb: Dwc2,
    pub devs: Devices,
    pub tree: UsbTree,
    pub systimer: SysTimer,
    pub rng: crate::periph::Rng,
    pub thermal: crate::periph::Thermal,
    pub pm: Pm,
    /// SPI0 master with the MCP3008 on CE0 (the shared BCM2711/BCM2835
    /// model, as on Pi 4; previously a plain register stub that never
    /// shifted a byte and never raised IRQ 54).
    pub spi: Spi,
    pub now: u64,
    pub unknown: Vec<u64>,
    pub dirty: bool,
}

impl Soc2835 {
    pub fn new(model: Model2835, ram_bytes: usize) -> Self {
        let ram_visible = ram_bytes.min(PERIPH as usize).min(512 << 20);
        let gpu = (model.gpu_mb() << 20).min(ram_visible / 4);
        let arm_ram = (ram_visible - gpu) as u64;
        let fb_max = (ram_visible as u64).saturating_sub(arm_ram);
        let mut mbox = Mailbox::new(arm_ram, fb_max, 1024, 768);
        mbox.revision = model.revision();
        // The USB keyboard on the DWC2 root port, as on the Pi 3's 3A+/Zero 2 W
        // (`usb_tree` in machine.rs): the only device these boards' single
        // OTG/root port carries in this machine. The tree was empty before, so
        // the kernel enumerated the root hub and nothing behind it.
        let mut devs = Devices::default();
        let mut tree = UsbTree::new();
        tree.add(emu_core::usb_hub::Node::Dev(emu_core::usb::DevId::Keyboard), None, &mut devs);
        Soc2835 {
            ram: vec![0; ram_visible], arm_ram, armctrl: ArmCtrl::new(),
            uart: Pl011::new(), aux: AuxUart::new(), mbox, sd: Sdhost::new(None),
            gpio: Gpio::new(),
            // BSC0 (i2c0, GPIO0/1) is the reserved EEPROM bus: no devices.
            // BSC1 (i2c1, GPIO2/3) is the general bus and carries the
            // board's BME280 at 0x76, as on Pi 4 (`I2c::new()`); both buses
            // were empty (`with_devices(vec![])`) before, so every guest
            // transfer NACKed.
            i2c0: I2c::with_devices(Vec::new()), i2c1: I2c::new(),
            usb: { let mut d = Dwc2::new(); d.port = None; d }, devs, tree,
            systimer: SysTimer::new(), rng: crate::periph::Rng::new(), thermal: crate::periph::Thermal::new(),
            pm: Pm::new(), spi: Spi::new(), now: 0, unknown: Vec::new(), dirty: true,
        }
    }

    fn note(&mut self, a: u64) {
        if !self.unknown.contains(&a) {
            self.unknown.push(a);
            if self.unknown.len() <= 32 {
                eprintln!("[pi1] unmodelled peripheral access at {a:#x}");
            }
        }
    }

    fn ram_slice(&mut self, a: u64, n: usize) -> Option<&mut [u8]> {
        let o = a as usize;
        if a < self.ram.len() as u64 && o + n <= self.ram.len() { Some(&mut self.ram[o..o + n]) } else { None }
    }

    pub fn mmio_read(&mut self, a: u64) -> Result<u32, Fault> {
        // The ARM sees the peripheral window at both 0x2000_0000 (our
        // primary decode) and its bus alias 0x7e00_0000 (root-level DT
        // nodes without soc ranges translation, e.g. the systimer,
        // land here). Fold the alias onto the primary window.
        let a = if (0x7e00_0000..0x7f00_0000).contains(&a) { a - 0x5e00_0000 } else { a };
        if (SDHOST..=0x2020_20ff).contains(&a) { return Ok(self.sd.read(a - SDHOST)); }
        self.dirty = true;
        Ok(match a {
            SYSTIMER..=0x2000_3fff => self.systimer.read(a - SYSTIMER),
            ARMCTRL..=0x2000_b3ff => self.armctrl.read(a - ARMCTRL),
            MBOX..=0x2000_b8bf => self.mbox.read(a - MBOX),
            PM..=0x2010_0113 => self.pm.read(a - PM),
            RNG..=0x2010_400f => self.rng.read(a - RNG),
            GPIO..=0x2020_00b3 => self.gpio.read(a - GPIO),
            UART0..=0x2020_1fff => self.uart.read(a - UART0),
            THERMAL..=0x2021_2007 => self.thermal.read(a - THERMAL),
            AUX..=0x2021_50ff => self.aux.read(a - AUX),
            SPI0..=0x2020_40ff => self.spi.read(a - SPI0),
            BSC0..=0x2020_5fff => self.i2c0.read(a - BSC0),
            BSC1..=0x2080_4fff => self.i2c1.read(a - BSC1),
            USB..=0x2098_ffff => self.usb.read(a - USB),
            _ => { self.note(a); 0 }
        })
    }

    pub fn mmio_write(&mut self, a: u64, v: u32, _size: usize) -> Result<(), Fault> {
        let a = if (0x7e00_0000..0x7f00_0000).contains(&a) { a - 0x5e00_0000 } else { a };
        if (SDHOST..=0x2020_20ff).contains(&a) { self.sd.write(a - SDHOST, v); return Ok(()); }
        self.dirty = true;
        match a {
            SYSTIMER..=0x2000_3fff => self.systimer.write(a - SYSTIMER, v),
            ARMCTRL..=0x2000_b3ff => self.armctrl.write(a - ARMCTRL, v),
            MBOX..=0x2000_b8bf => { let ram_len = self.ram.len(); let _ = ram_len; self.mbox.write(a - MBOX, v, &mut self.ram); }
            PM..=0x2010_0113 => self.pm.write(a - PM, v),
            RNG..=0x2010_400f => self.rng.write(a - RNG, v),
            GPIO..=0x2020_00b3 => {
                let ce0_before = self.gpio.level(8);
                self.gpio.write(a - GPIO, v);
                if self.gpio.level(8) && !ce0_before { self.spi.deselect(); } // CE0 released
            }
            UART0..=0x2020_1fff => self.uart.write(a - UART0, v),
            THERMAL..=0x2021_2007 => self.thermal.write(a - THERMAL, v),
            AUX..=0x2021_50ff => self.aux.write(a - AUX, v),
            SPI0..=0x2020_40ff => { let ce0 = !self.gpio.level(8); self.spi.write(a - SPI0, v, ce0); }
            BSC0..=0x2020_5fff => self.i2c0.write(a - BSC0, v),
            BSC1..=0x2080_4fff => self.i2c1.write(a - BSC1, v),
            USB..=0x2098_ffff => self.usb.write_bus(a - USB, v, &mut self.ram, &mut emu_core::usb_hub::TreeBus { tree: &mut self.tree, devs: &mut self.devs }),
            _ => self.note(a),
        }
        Ok(())
    }

    /// Refresh interrupt levels from device state (called once per step slice).
    pub fn update_irqs(&mut self, now: u64) {
        self.now = now;
        self.systimer.set_now(now);
        self.pm.now = now;
        for k in 0..4 {
            // System-timer match lines are GPU interrupts TIMER0..3
            // (bank 1 bits 0..3), not basic-register bits: the vendor
            // DT encodes them <1 0>..<1 3> and irq-bcm2835 xlate makes
            // hwirq=(bank<<5)|bit, so the kernel enables bank-1 bits.
            self.armctrl.set_gpu(k, self.systimer.irq(k));
        }
        // ARM mailbox = basic-register bit 1 (binding doc bank-0 list).
        self.armctrl.set_arm(1, self.mbox.irq());
        self.armctrl.set_gpu(IRQ_UART0, self.uart.irq());
        self.armctrl.set_gpu(IRQ_AUX, self.aux.irq());
        self.armctrl.set_gpu(IRQ_SDHOST, self.sd.irq());
        self.armctrl.set_gpu(IRQ_SPI0, self.spi.irq());
        self.armctrl.set_gpu(IRQ_I2C, self.i2c0.irq() || self.i2c1.irq());
        self.armctrl.set_gpu(IRQ_USB, self.usb.irq());
        let gpio_banks = self.gpio.irq();
        for (i, &level) in gpio_banks.iter().enumerate() {
            self.armctrl.set_gpu(IRQ_GPIO0 + i, level);
        }
        self.armctrl.set_gpu(52, gpio_banks.iter().any(|&b| b));
        // Frames/SOF advance here, as the Pi 3/Pi 4 machines' usb_tick does:
        // without it the DWC2 frame counter stays at 0 and held interrupt
        // INs neither complete on poll's schedule nor NAK on timeout, so
        // the guest's hid interrupt URB never delivers a report.
        self.usb.tick(now);
        self.usb.poll(&mut self.ram, &mut emu_core::usb_hub::TreeBus { tree: &mut self.tree, devs: &mut self.devs });
    }
}

macro_rules! ram_rw {
    ($r:ident, $w:ident, $t:ty, $n:expr) => {
        #[inline]
        fn $r(&mut self, a: u64) -> Result<$t, Fault> {
            if let Some(s) = self.ram_slice(a, $n) { return Ok(<$t>::from_le_bytes(s.try_into().unwrap())); }
            let v = self.mmio_read(a & !3)? as u64 >> (8 * (a & 3));
            Ok(v as $t)
        }
        #[inline]
        fn $w(&mut self, a: u64, v: $t) -> Result<(), Fault> {
            if let Some(s) = self.ram_slice(a, $n) { s.copy_from_slice(&v.to_le_bytes()); return Ok(()); }
            self.mmio_write(a, v as u32, $n)
        }
    };
}

impl Bus for Soc2835 {
    ram_rw!(read8, write8, u8, 1);
    ram_rw!(read16, write16, u16, 2);
    ram_rw!(read32, write32, u32, 4);
    fn read64(&mut self, a: u64) -> Result<u64, Fault> {
        if let Some(s) = self.ram_slice(a, 8) { return Ok(u64::from_le_bytes(s.try_into().unwrap())); }
        let lo = self.mmio_read(a)? as u64;
        let hi = self.mmio_read(a + 4)? as u64;
        Ok(lo | (hi << 32))
    }
    fn write64(&mut self, a: u64, v: u64) -> Result<(), Fault> {
        if let Some(s) = self.ram_slice(a, 8) { s.copy_from_slice(&v.to_le_bytes()); return Ok(()); }
        self.mmio_write(a, v as u32, 4)?;
        self.mmio_write(a + 4, (v >> 32) as u32, 4)
    }
}

pub struct Machine2835 {
    pub model: Model2835,
    pub cpus: Vec<Cpu>,
    pub state: Vec<CoreState>,
    pub soc: Soc2835,
    pub now: u64,
    pub irqs: u64,
    pub exceptions: u64,
    /// PI1_TRACE exception histogram (kind, fault-pc) -> count; kept
    /// on the machine (not a `run()` local) so it survives the
    /// serial runner's per-slice `run()` calls.
    pub exc_hist: std::collections::HashMap<(u32, u32), u64>,
    pub last_stop_core: usize,
    pub breakpoints: emu_core::debug::Breakpoints,
    waiting: bool,
}

impl Machine2835 {
    pub fn new(model: Model2835, ram_bytes: usize) -> Self {
        let mut cpu = Cpu::new();
        cpu.set_model(ARM1176JZF_S);
        cpu.mpidr = 0x8000_0000;
        Machine2835 {
            model, cpus: vec![cpu], state: vec![CoreState::Run],
            soc: Soc2835::new(model, ram_bytes), now: 0, irqs: 0, exceptions: 0,
            exc_hist: std::collections::HashMap::new(),
            last_stop_core: 0, breakpoints: Default::default(), waiting: false,
        }
    }

    pub fn load(&mut self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        let o = addr as usize;
        if o + data.len() > self.soc.ram.len() { return Err(Fault::Unmapped); }
        self.soc.ram[o..o + data.len()].copy_from_slice(data);
        Ok(())
    }

    /// ARM32 Linux entry: r0=0, r1=~0 (DT machine id), r2=DTB, SVC mode, MMU off.
    pub fn boot_linux(&mut self, entry: u32, dtb: u32) {
        self.cpus[0] = {
            let mut cpu = Cpu::new();
            cpu.set_model(ARM1176JZF_S);
            cpu.mpidr = 0x8000_0000;
            cpu.undef_to_guest = true;
            cpu
        };
        let cpu = &mut self.cpus[0];
        cpu.set_entry(entry);
        cpu.sctlr &= !(1 | 1 << 2 | 1 << 12);
        cpu.r[0] = 0;
        cpu.r[1] = u32::MAX;
        cpu.r[2] = dtb;
        self.state[0] = CoreState::Run;
        self.waiting = false;
        self.update_irqs();
    }

    fn update_irqs(&mut self) {
        let now = self.now;
        self.soc.update_irqs(now);
        let irq = self.soc.armctrl.irq();
        self.cpus[0].set_irq(irq, false);
    }

    pub fn instret(&self) -> u64 { self.cpus[0].instret }

    pub fn run(&mut self, budget: u64) -> Stop {
        let end = self.instret().saturating_add(budget);
        let mut storm = 0u32;
        // PI1_TRACE gating (hardening): diagnostics are env-gated and
        // bounded — per-exception headers for the first 10 exceptions,
        // the memory-context dump for the first 3, and every exception
        // counted into a (kind, fault-pc) histogram printed at most
        // once per 100M-insn heartbeat. The one-off whole-RAM scans
        // used to hunt the DTB-at-0x100 collision (16 KiB L1 dump +
        // 1 MiB section-descriptor sweep on exception #1) are removed:
        // they cost seconds of wall time on the first fault and are
        // no longer needed now that the boot path is understood.
        let trace = std::env::var_os("PI1_TRACE").is_some();
        let mut last_heartbeat = 0u64;
        loop {
            if self.instret() >= end { return Stop::Budget; }
            self.update_irqs();
            if self.waiting {
                if !self.soc.armctrl.irq() {
                    let t = self.soc.systimer.next_event().unwrap_or(self.now + 10_000_000).max(self.now);
                    self.now = t;
                    continue;
                }
                self.waiting = false;
            }
            if self.breakpoints.at.contains(&(self.cpus[0].r[15] as u64)) {
                return Stop::Breakpoint(0);
            }
            if trace && self.instret() >= last_heartbeat + 100_000_000 {
                last_heartbeat = self.instret();
                let c = &self.cpus[0];
                eprintln!("[pi1-trace] insns={} pc={:#x} lr={:#x} spsr={:#x} cpsr={:#x} sctlr={:#x} irq={} armctrl_basic={:#x} systimer_cs={:#x} cmp0={:#x} cmp1={:#x}", c.instret, c.r[15], c.r[14], c.spsr(), c.cpsr, c.sctlr, self.soc.armctrl.irq(), self.soc.armctrl.basic_pending(), self.soc.systimer.read(0), self.soc.systimer.read(0x0c), self.soc.systimer.read(0x10));
                if !self.exc_hist.is_empty() {
                    let mut top: Vec<(&(u32, u32), &u64)> = self.exc_hist.iter().collect();
                    top.sort_by(|a, b| b.1.cmp(a.1));
                    eprintln!("[pi1-trace] exception histogram (kind,faultpc)=count, top: {}", top.iter().take(8).map(|((k, p), n)| format!("({k:#x},{p:#x})={n}")).collect::<Vec<_>>().join(" "));
                }
            }
            match self.cpus[0].step(&mut self.soc) {
                Ok(()) => { storm = 0; self.now += 2; }
                Err(Trap::Wait) => { self.waiting = true; }
                Err(Trap::Interrupt(..)) => { self.irqs += 1; storm = 0; self.now += 2; }
                Err(Trap::Exception(kind, _)) => {
                    self.exceptions += 1;
                    if trace {
                        let c = &self.cpus[0];
                        // Faulting pc: data-abort returns fault+8, the
                        // other synchronous exceptions fault+4 (SWI's
                        // return is the next instruction).
                        let fault_pc = if kind == 0x25 { c.r[14].wrapping_sub(8) } else { c.r[14].wrapping_sub(4) };
                        *self.exc_hist.entry((kind, fault_pc)).or_insert(0) += 1;
                    }
                    if trace && self.exceptions <= 10 {
                        let c = &self.cpus[0];
                        eprintln!("[pi1-trace] exc#{} pc={:#x} lr={:#x} spsr={:#x} cpsr={:#x} dfsr={:#x} dfar={:#x} ifsr={:#x} ifar={:#x} sctlr={:#x} ttbr0={:#x} dacr={:#x}", self.exceptions, c.r[15], c.r[14], c.spsr(), c.cpsr, c.dfsr, c.dfar, c.ifsr, c.ifar, c.sctlr, c.ttbr0, c.dacr);
                        if self.exceptions <= 3 {
                            let fa = (c.r[14].wrapping_sub(4)) as usize;
                            let w = if fa + 4 <= self.soc.ram.len() { u32::from_le_bytes(self.soc.ram[fa..fa + 4].try_into().unwrap()) } else { 0 };
                            let v100: Vec<String> = (0..16).step_by(4).map(|i| format!("{:08x}", u32::from_le_bytes(self.soc.ram[0x100 + i..0x104 + i].try_into().unwrap()))).collect();
                            let l1base = (c.ttbr0 & !0x3fff) as usize;
                            let l1fff = if l1base + 0x4000 <= self.soc.ram.len() { u32::from_le_bytes(self.soc.ram[l1base + 0x3ffc..l1base + 0x4000].try_into().unwrap()) } else { 0 };
                            let rd = |idx: usize| -> u32 { let a = l1base + idx * 4; if a + 4 <= self.soc.ram.len() { u32::from_le_bytes(self.soc.ram[a..a + 4].try_into().unwrap()) } else { 0 } };
                            eprintln!("[pi1-trace] faulting word @lr-4={:#x}: {:#010x}; mem[0x100..0x140]={}; L1[fff]={:#010x} L1[c00]={:#010x} L1[800]={:#010x} L1[fff8..]= {:#010x} {:#010x} {:#010x} {:#010x} ttbcr={:#x} ttbr1={:#x}", c.r[14] - 4, w, v100.join(" "), l1fff, rd(0xc00), rd(0x800), rd(0xff8), rd(0xff9), rd(0xffa), rd(0xfff), c.ttbcr, c.ttbr1);
                        }
                    }
                    storm += 1;
                    self.now += 2;
                    if storm > 10_000 {
                        let c = &self.cpus[0];
                        return Stop::ExceptionStorm {
                            pc: c.r[15] as u64,
                            esr: (c.dfsr as u64) << 32 | c.ifsr as u64,
                            elr: c.r[14] as u64,
                            far: c.dfar as u64,
                            el: 1,
                        };
                    }
                }
                Err(Trap::HostCall(_)) => { self.now += 2; }
                Err(Trap::Unimplemented(pc, word)) => return Stop::Unimplemented(pc, word),
                Err(Trap::Brk(n)) => return Stop::Brk(n),
                Err(Trap::Hlt(n)) => return Stop::Hlt(n),
            }
            if let Some(halt) = self.soc.pm.expired() { return if halt { Stop::PowerOff } else { Stop::Reset }; }
        }
    }

    pub fn idle_until(&mut self, time_ns: u64) {
        if time_ns > self.now { self.now = time_ns; }
        self.soc.systimer.set_now(self.now);
        self.soc.pm.now = self.now;
        self.update_irqs();
    }

    /// Serial console input (the PL011, ttyAMA0 on these boards).
    pub fn serial_input(&mut self, b: u8) -> bool {
        // Pacing contract (shared serial runner): refuse the byte when
        // the PL011 RX FIFO is full so the host keeps it pending and
        // retries after the guest drains, instead of dropping input.
        if !self.soc.uart.rx_room() { return false; }
        self.soc.uart.push_rx(b);
        true
    }
    pub fn serial_output(&self) -> &[u8] { &self.soc.uart.out }
    pub fn take_serial_output(&mut self) -> Vec<u8> { std::mem::take(&mut self.soc.uart.out) }

    pub fn debug_read(&mut self, _k: usize, va: u64, len: usize) -> Option<Vec<u8>> {
        // Identity-phys debug access (pre-MMU gdb use; VA==PA after the
        // kernel's identity-mapped sections cover most of RAM).
        let o = va as usize;
        if o + len > self.soc.ram.len() { return None; }
        Some(self.soc.ram[o..o + len].to_vec())
    }
    pub fn debug_write(&mut self, _k: usize, va: u64, data: &[u8]) -> bool {
        let o = va as usize;
        if o + data.len() > self.soc.ram.len() { return false; }
        self.soc.ram[o..o + data.len()].copy_from_slice(data);
        true
    }
    pub fn debug_breakpoint(&mut self, addr: u64, insert: bool) { self.breakpoints.set(addr, insert); }
    pub fn debug_watch(&mut self, addr: u64, len: u64, kind: u8, insert: bool) {
        self.cpus[0].set_watch(addr, len, kind, insert);
    }
    pub fn debug_step(&mut self, _k: usize) -> Option<Stop> {
        match self.run(1) { Stop::Budget => None, s => Some(s) }
    }
}

const SNAP_MAGIC: &[u8; 8] = b"SBCPI1S1";

impl Machine2835 {
    /// Serialize the whole machine (deflate-compressed; RAM keeps only
    /// non-zero pages), in the Pi 3 machine's layout style: a magic, a
    /// version tag, then each block's own `save_state` in a fixed order.
    /// Refused while the card is `--sd-persist` (its writes are in the
    /// image, which a snapshot cannot bring back — as on the H3/RK3288
    /// machines' `check_disk`) or while a host-installed I2C device is on
    /// either bus (trait objects are not in the BSC format above).
    /// Diagnostic/debug configuration is not guest state and stays out:
    /// the exception histogram, breakpoints and CPU watchpoints (the
    /// Pi 3's restore keeps those from the machine it loads into, and so
    /// does the in-place CPU load below).
    pub fn save(&self) -> Result<Vec<u8>, String> {
        emu_core::snap::check_disk(self.soc.sd.disk.as_deref())?;
        if !self.soc.i2c0.devices.is_empty() || !self.soc.i2c1.devices.is_empty() {
            return Err("host-installed I2C devices are not in this snapshot format".into());
        }
        use emu_core::snap::Snap;
        let mut w = emu_core::snap::W::default();
        w.tag("pi1-machine-v1");
        w.u8(self.model as u8);
        w.u64(self.now); w.u64(self.exceptions); w.u64(self.irqs);
        w.bool(self.waiting);
        w.u8(match self.state[0] { CoreState::Off => 0, CoreState::Run => 1, CoreState::Wfi => 2, CoreState::Wfe => 3 });
        w.u64(self.soc.now); w.u64(self.soc.arm_ram);
        self.cpus[0].save(&mut w);
        self.soc.armctrl.save_state(&mut w);
        self.soc.uart.save_state(&mut w);
        self.soc.aux.save_state(&mut w);
        self.soc.mbox.save_state(&mut w);
        self.soc.mbox.save_firmware_state(&mut w);
        w.u32(self.soc.mbox.domains_off); w.bool(self.soc.mbox.vchiq);
        w.opt_u64(self.soc.mbox.vchiq_init.map(|v| v as u64));
        self.soc.sd.save_state(&mut w);
        self.soc.gpio.save_state(&mut w);
        self.soc.i2c0.save_state(&mut w);
        self.soc.i2c1.save_state(&mut w);
        self.soc.usb.save_state(&mut w);
        self.soc.devs.save(&mut w);
        self.soc.tree.save(&mut w);
        self.soc.systimer.save_state(&mut w);
        self.soc.rng.save_state(&mut w);
        self.soc.thermal.save_state(&mut w);
        self.soc.pm.save_state(&mut w);
        self.soc.spi.save_state(&mut w);
        self.soc.unknown.save(&mut w);
        emu_core::snap::save_ram(&mut w, &self.soc.ram);
        let mut out = SNAP_MAGIC.to_vec();
        out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&w.0, 1));
        Ok(out)
    }

    /// Restore a snapshot into a machine made with the same options (model,
    /// RAM for Linux, card). The CPU loads in place: its TLB/JIT are flushed
    /// by the arm-a32 snapshot hook, and its model/watchpoints stay this
    /// machine's, as on the Pi 3.
    pub fn restore(&mut self, snap: &[u8]) -> Result<(), String> {
        if snap.len() < 8 || &snap[..8] != SNAP_MAGIC { return Err("not a Raspberry Pi 1 snapshot".into()); }
        let raw = miniz_oxide::inflate::decompress_to_vec(&snap[8..]).map_err(|e| format!("the snapshot is damaged ({:?})", e.status))?;
        use emu_core::snap::Snap;
        let e = |e: emu_core::snap::SnapError| e.0;
        let mut r = emu_core::snap::R::new(&raw);
        r.tag("pi1-machine-v1").map_err(e)?;
        let model = r.u8().map_err(e)?;
        if model != self.model as u8 { return Err(format!("the snapshot is of another model (this machine: --model {})", self.model.id())); }
        let (now, exceptions, irqs) = (r.u64().map_err(e)?, r.u64().map_err(e)?, r.u64().map_err(e)?);
        let waiting = r.bool().map_err(e)?;
        let state = match r.u8().map_err(e)? { 0 => CoreState::Off, 2 => CoreState::Wfi, 3 => CoreState::Wfe, _ => CoreState::Run };
        let soc_now = r.u64().map_err(e)?;
        let arm_ram = r.u64().map_err(e)?;
        if arm_ram != self.soc.arm_ram {
            return Err(format!("the snapshot's machine has {} MiB for Linux, this one {} (--ram-mb)", arm_ram >> 20, self.soc.arm_ram >> 20));
        }
        (self.now, self.exceptions, self.irqs, self.waiting, self.state[0]) = (now, exceptions, irqs, waiting, state);
        self.soc.now = soc_now;
        self.cpus[0].load(&mut r).map_err(e)?;
        self.soc.armctrl.load_state(&mut r).map_err(e)?;
        self.soc.uart.load_state(&mut r).map_err(e)?;
        self.soc.aux.load_state(&mut r).map_err(e)?;
        self.soc.mbox.load_state(&mut r).map_err(e)?;
        self.soc.mbox.load_firmware_state(&mut r).map_err(e)?;
        self.soc.mbox.domains_off = r.u32().map_err(e)?;
        self.soc.mbox.vchiq = r.bool().map_err(e)?;
        self.soc.mbox.vchiq_init = r.opt_u64().map_err(e)?.map(|v| v as u32);
        self.soc.sd.load_state(&mut r).map_err(e)?;
        self.soc.gpio.load_state(&mut r).map_err(e)?;
        self.soc.i2c0.load_state(&mut r).map_err(e)?;
        self.soc.i2c1.load_state(&mut r).map_err(e)?;
        self.soc.usb.load_state(&mut r, &mut self.soc.devs.kbd, false).map_err(e)?;
        self.soc.devs.load(&mut r).map_err(e)?;
        self.soc.tree.load(&mut r).map_err(e)?;
        self.soc.systimer.load_state(&mut r).map_err(e)?;
        self.soc.rng.load_state(&mut r).map_err(e)?;
        self.soc.thermal.load_state(&mut r).map_err(e)?;
        self.soc.pm.load_state(&mut r).map_err(e)?;
        self.soc.spi.load_state(&mut r).map_err(e)?;
        self.soc.unknown.load(&mut r).map_err(e)?;
        emu_core::snap::load_ram(&mut r, &mut self.soc.ram).map_err(e)?;
        self.last_stop_core = 0;
        self.soc.dirty = true;
        self.update_irqs();
        Ok(())
    }
}

pub const KERNEL_ADDR: u32 = 0x8000;
// The firmware passes the DTB at 0x100 (below the kernel load address:
// the zImage decompresses upwards from 0x8000 and would overwrite a
// DTB placed anywhere in the decompressed kernel's span). We place it
// at 0x200 instead: the kernel's low-vector page copy spans 0x0..0x200,
// and an undefined-exception handler stub there executed DTB magic
// bytes as instructions (verified by trace) when the DTB sat at 0x100.
pub const DTB_ADDR: u32 = 0x200;
pub const INITRD_ADDR: u32 = 0x200_0000;
pub const DEFAULT_CMDLINE: &str = "console=ttyAMA0,115200 earlycon=pl011,mmio32,0x20201000 rdinit=/init loglevel=6";

pub use bcm2711::boot::SdBoot;

/// `config.txt`, `cmdline.txt`, the kernel and its initramfs from the card's
/// boot partition, as the firmware of `model` reads them (the Pi 3's
/// `boot::read_sd_boot`, for the BCM2835's firmware description). The kernel
/// is the card's 32-bit zImage as stored (the Pi 1 firmware loads it as is;
/// `read_sd_boot_for`'s gunzip only fires on a gzip file, which a zImage is
/// not), and the device tree is still the one `boot_linux` generates — the
/// card's own `.dtb` is not consulted, exactly as on Pi 3/Pi 4.
pub fn read_sd_boot(disk: &mut dyn bcm2711::sdhci::Disk, model: Model2835) -> Result<SdBoot, String> {
    bcm2711::boot::read_sd_boot_for(disk, &model.firmware())
}

/// Direct ARM32 Linux boot: zImage at 0x8000, generated DTB at
/// `DTB_ADDR`, initrd at `INITRD_ADDR` (all inside the first 512 MiB).
pub fn boot_linux(m: &mut Machine2835, kernel: &[u8], initrd: Option<&[u8]>, cmdline: &str) -> Result<(), String> {
    if kernel.get(0x24..0x28) != Some(&[0x18, 0x28, 0x6f, 0x01]) {
        return Err("kernel is not an ARM zImage (magic 0x016f2818 missing)".into());
    }
    let ram = m.soc.ram.len() as u32;
    let initrd_range = initrd.map(|d| (INITRD_ADDR, INITRD_ADDR + d.len() as u32));
    if let Some((_, e)) = initrd_range { if e > ram { return Err("initrd does not fit in RAM".into()); } }
    let dtb = build_fdt(m.model, m.soc.arm_ram, cmdline, initrd_range);
    if let Ok(p) = std::env::var("PI1_DUMP_DTB") {
        let _ = std::fs::write(&p, &dtb);
    }
    if (DTB_ADDR as usize) + dtb.len() > INITRD_ADDR as usize {
        return Err("device tree too large for its load slot".into());
    }
    m.load(KERNEL_ADDR as u64, kernel).map_err(|_| "kernel does not fit in RAM")?;
    m.load(DTB_ADDR as u64, &dtb).map_err(|_| "device tree does not fit in RAM")?;
    if let Some(data) = initrd {
        m.load(INITRD_ADDR as u64, data).map_err(|_| "initrd does not fit in RAM")?;
    }
    m.boot_linux(KERNEL_ADDR, DTB_ADDR);
    Ok(())
}

/// Reduced BCM2835 device tree (the subset of nodes this machine models,
/// with vendor interrupt numbers). See docs/zero-v1-scoping.md.
pub fn build_fdt(model: Model2835, arm_ram: u64, cmdline: &str, initrd: Option<(u32, u32)>) -> Vec<u8> {
    use emu_core::fdt::Fdt;
    // brcm,bcm2835-armctrl-ic #interrupt-cells=2: <bank, bit-in-bank>
    // (bank 1 = GPU interrupts 0..31, bank 2 = 32..63); irq-bcm2835
    // xlate forms hwirq=(bank<<5)|bit.
    fn gpu(n: u32) -> [u32; 2] { [1 + (n >= 32) as u32, n % 32] }
    let mut f = Fdt::default();
    // phandles
    let intc = 1u32;
    let clk_uart = 2u32;
    let clk_i2c = 3u32;
    let mbox = 4u32;
    let clk_core = 5u32;
    let gpio_ph = 6u32;
    f.begin("");
    let root_compat = match model {
        Model2835::Zero => "raspberrypi,model-zero",
        Model2835::ZeroW => "raspberrypi,model-zero-w",
        Model2835::Pi1BPlus => "raspberrypi,model-b-plus",
    };
    f.strs("compatible", &[root_compat, "brcm,bcm2835"]);
    f.str("model", model.name());
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[1]);
    f.cells("interrupt-parent", &[intc]);
    f.begin("memory@0");
    f.str("device_type", "memory");
    f.cells("reg", &[0, arm_ram as u32]);
    f.end();
    f.begin("chosen");
    f.str("bootargs", cmdline);
    if let Some((s, e)) = initrd {
        f.cells("linux,initrd-start", &[s]);
        f.cells("linux,initrd-end", &[e]);
    }
    f.end();
    f.begin("cpus");
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[0]);
    f.begin("cpu@0");
    f.str("compatible", "arm,arm1176jzf-s");
    f.str("device_type", "cpu");
    f.cells("reg", &[0]);
    f.cells("clock-frequency", &[match model { Model2835::Pi1BPlus => 700_000_000, _ => 1_000_000_000 }]);
    f.end();
    f.end();
    f.begin("clk-osc");
    f.str("compatible", "fixed-clock");
    f.cells("#clock-cells", &[0]);
    f.cells("clock-frequency", &[19_200_000]);
    f.str("clock-output-names", "osc");
    f.cells("phandle", &[clk_uart]);
    f.end();
    f.begin("timer");
    f.str("compatible", "brcm,bcm2835-system-timer");
    f.cells("reg", &[0x7e00_3000, 0x1000]);
    f.cells("clock-frequency", &[1_000_000]);
    f.cells("interrupts", &[1, 0, 1, 1, 1, 2, 1, 3]);
    f.end();
    f.begin("soc");
    f.strs("compatible", &["brcm,bcm2835-soc", "simple-bus"]);
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[1]);
    f.cells("ranges", &[0x7e00_0000, 0x2000_0000, 0x0200_0000]);
    // ARMINT controller (the BCM2835 family's shared IRQ block)
    f.begin("interrupt-controller@7e00b200");
    f.str("compatible", "brcm,bcm2835-armctrl-ic");
    f.cells("reg", &[0x7e00_b200, 0x200]);
    f.empty("interrupt-controller");
    f.cells("#interrupt-cells", &[2]);
    f.cells("phandle", &[intc]);
    f.end();
    f.begin("mailbox@7e00b880");
    f.str("compatible", "brcm,bcm2835-mbox");
    f.cells("reg", &[0x7e00_b880, 0x40]);
    f.cells("interrupts", &[0, 1]);
    f.cells("#mbox-cells", &[0]);
    f.cells("phandle", &[mbox]);
    f.end();
    f.begin("gpio@7e200000");
    f.str("compatible", "brcm,bcm2835-gpio");
    f.cells("reg", &[0x7e20_0000, 0xb4]);
    f.cells("interrupts", &[2, 17, 2, 18, 2, 19, 2, 20]);
    f.cells("#gpio-cells", &[2]);
    f.empty("gpio-controller");
    // Referenced by spi0's cs-gpios (CE0 is GPIO8, active low), as in
    // the Pi 4 tree; without the phandle the kernel cannot resolve it.
    f.cells("phandle", &[gpio_ph]);
    f.end();
    f.begin("uart0@7e201000");
    f.strs("compatible", &["arm,pl011", "arm,primecell"]);
    f.cells("reg", &[0x7e20_1000, 0x1000]);
    f.cells("interrupts", &gpu(57));
    f.cells("clocks", &[clk_uart, clk_uart]);
    f.strs("clock-names", &["apb_pclk", "uartclk"]);
    f.end();
    f.begin("i2c0@7e205000");
    f.str("compatible", "brcm,bcm2835-i2c");
    f.cells("reg", &[0x7e20_5000, 0x1000]);
    f.cells("interrupts", &gpu(IRQ_I2C as u32));
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[0]);
    f.cells("clocks", &[clk_i2c]);
    // Without clock-frequency the driver logs "Could not read
    // clock-frequency property" (boot-proven) and falls back to its
    // default; state the 100 kHz bus speed explicitly, as Pi 4 does.
    f.cells("clock-frequency", &[100_000]);
    f.str("status", "okay");
    f.end();
    // BSC1 vendor bus address 0x7e80_4000 (phys 0x2080_4000 via the
    // soc ranges below); the previous 0x7e50_4000 was the digit-shifted
    // twin of the old wrong code constant (see BSC1 above).
    f.begin("i2c1@7e804000");
    f.str("compatible", "brcm,bcm2835-i2c");
    f.cells("reg", &[0x7e80_4000, 0x1000]);
    f.cells("interrupts", &gpu(IRQ_I2C as u32));
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[0]);
    f.cells("clocks", &[clk_i2c]);
    f.cells("clock-frequency", &[100_000]);
    f.str("status", "okay");
    f.end();
    f.begin("spi0@7e204000");
    f.str("compatible", "brcm,bcm2835-spi");
    f.cells("reg", &[0x7e20_4000, 0x1000]);
    f.cells("interrupts", &gpu(IRQ_SPI0 as u32));
    // spi-bcm2835 probe fails with "error -ENOENT: could not get clk"
    // without a clocks property (boot-proven); the fixed core clock
    // (250 MHz) is the rate source, as on Pi 4.
    f.cells("clocks", &[clk_core]);
    f.cells("#address-cells", &[1]);
    f.cells("#size-cells", &[0]);
    // CE0 as GPIO8 like the Pi 4 tree (active low): the driver then
    // asserts CE0 by driving GPIO8 low, which is exactly the level
    // the SPI model keys its MCP3008 reply on. The hardware-CS path
    // (CS register CE bits) is not modelled.
    f.cells("cs-gpios", &[gpio_ph, 8, 1]);
    f.str("status", "okay");
    // spidev on CE0, the dtoverlay=spi=on spelling: without a child
    // node the kernel registers no SPI device and /dev/spidev0.0 never
    // appears even with spi-bcm2835 + spidev loaded.
    f.begin("spidev@0");
    f.str("compatible", "spidev");
    f.cells("reg", &[0]);
    f.cells("spi-max-frequency", &[1_000_000]);
    f.end();
    f.end();
    f.begin("sdhost@7e202000");
    f.str("compatible", "brcm,bcm2835-sdhost");
    f.cells("reg", &[0x7e20_2000, 0x100]);
    f.cells("interrupts", &gpu(IRQ_SDHOST as u32));
    // The sdhost driver requires a gettable clock (probe fails
    // -ENOENT without one); mirror the Pi 3 tree's fixed core clock.
    // Direct boot carries no SD media either way.
    f.cells("clocks", &[clk_core]);
    f.cells("bus-width", &[4]);
    f.end();
    f.begin("usb@7e980000");
    f.str("compatible", "brcm,bcm2835-usb");
    f.cells("reg", &[0x7e98_0000, 0x20_0000]);
    f.cells("interrupts", &gpu(IRQ_USB as u32));
    f.str("dr_mode", "host");
    f.end();
    f.begin("rng@7e104000");
    f.str("compatible", "brcm,bcm2835-rng");
    f.cells("reg", &[0x7e10_4000, 0x10]);
    f.cells("interrupts", &gpu(61));
    f.end();
    f.begin("watchdog@7e100000");
    f.str("compatible", "brcm,bcm2835-watchdog");
    f.cells("reg", &[0x7e10_0000, 0x1000]);
    f.end();
    // fixed I2C clock at the soc level (simple phandle, no consumer clock-domain logic)
    f.end(); // soc
    f.begin("clk-core");
    f.str("compatible", "fixed-clock");
    f.cells("#clock-cells", &[0]);
    f.cells("clock-frequency", &[250_000_000]);
    f.str("clock-output-names", "core");
    f.cells("phandle", &[clk_core]);
    f.end();
    f.begin("clk-i2c");
    f.str("compatible", "fixed-clock");
    f.cells("#clock-cells", &[0]);
    f.cells("clock-frequency", &[100_000_000]);
    f.str("clock-output-names", "i2c");
    f.cells("phandle", &[clk_i2c]);
    f.end();
    f.end();
    f.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    // BSC register offsets (shared with the guest helper in
    // scripts/pi1-bus-helper.c): C, S, DLEN, A, FIFO.
    const BSC_C: u64 = 0x00;
    const BSC_S: u64 = 0x04;
    const BSC_DLEN: u64 = 0x08;
    const BSC_A: u64 = 0x0c;
    const BSC_FIFO: u64 = 0x10;

    #[test]
    fn pi1_bsc1_bme280_chip_id_and_nack() {
        let mut s = Soc2835::new(Model2835::ZeroW, 64 << 20);
        // Write the register pointer 0xD0 to the BME280 at 0x76 on BSC1.
        // Order is the driver's: ST first, then the FIFO byte when TXW.
        s.mmio_write(BSC1 + BSC_A, 0x76, 4).unwrap();
        s.mmio_write(BSC1 + BSC_DLEN, 1, 4).unwrap();
        s.mmio_write(BSC1 + BSC_C, 1 << 7, 4).unwrap(); // ST
        s.mmio_write(BSC1 + BSC_FIFO, 0xd0, 4).unwrap();
        let st = s.mmio_read(BSC1 + BSC_S).unwrap();
        assert_ne!(st & (1 << 1), 0, "DONE expected, S={st:#x}");
        assert_eq!(st & (1 << 8), 0, "no ERR expected at 0x76, S={st:#x}");
        s.mmio_write(BSC1 + BSC_S, 1 << 1, 4).unwrap(); // clear DONE
        // Repeated-start read of the chip-id register.
        s.mmio_write(BSC1 + BSC_DLEN, 1, 4).unwrap();
        s.mmio_write(BSC1 + BSC_C, (1 << 7) | 1, 4).unwrap(); // ST|READ
        let st = s.mmio_read(BSC1 + BSC_S).unwrap();
        assert_ne!(st & (1 << 1), 0, "DONE expected, S={st:#x}");
        assert_eq!(s.mmio_read(BSC1 + BSC_FIFO).unwrap(), 0x60, "BME280 chip id");
        // An address with no device NACKs (ERR|DONE).
        s.mmio_write(BSC1 + BSC_S, (1 << 1) | (1 << 8), 4).unwrap();
        s.mmio_write(BSC1 + BSC_A, 0x77, 4).unwrap();
        s.mmio_write(BSC1 + BSC_DLEN, 1, 4).unwrap();
        s.mmio_write(BSC1 + BSC_C, (1 << 7) | 1, 4).unwrap();
        let st = s.mmio_read(BSC1 + BSC_S).unwrap();
        assert_ne!(st & (1 << 8), 0, "ERR expected at 0x77, S={st:#x}");
        assert_ne!(st & (1 << 1), 0, "DONE expected, S={st:#x}");
    }

    #[test]
    fn pi1_spi0_mcp3008_channel2() {
        let mut s = Soc2835::new(Model2835::ZeroW, 64 << 20);
        // Assert CE0 the way the cs-gpios driver does: GPIO8 as an output
        // driven low (the pin otherwise sits at its pull-up, deasserted).
        s.mmio_write(GPIO, 1 << 24, 4).unwrap(); // GPFSEL0: pin8 = output
        s.mmio_write(GPIO + 0x28, 1 << 8, 4).unwrap(); // GPCLR0: pin8 low
        // CS=TA|INTD, then clock the MCP3008 command for single-ended CH2
        // (1.65 V of 3.3 V -> code 512) and read the two result bytes.
        s.mmio_write(SPI0, (1 << 7) | (1 << 9), 4).unwrap();
        s.mmio_write(SPI0 + 4, 0x68, 4).unwrap(); // start|single|ch2<<2
        let _ = s.mmio_read(SPI0 + 4).unwrap();
        s.mmio_write(SPI0 + 4, 0, 4).unwrap();
        let r0 = s.mmio_read(SPI0 + 4).unwrap();
        s.mmio_write(SPI0 + 4, 0, 4).unwrap();
        let r1 = s.mmio_read(SPI0 + 4).unwrap();
        s.mmio_write(SPI0, 0, 4).unwrap(); // TA off
        let v = ((r0 as u16) << 2) | ((r1 as u16) >> 6);
        assert_eq!(v, 512, "MCP3008 CH2 code (r0={r0:#x} r1={r1:#x})");
    }

    #[test]
    fn pi1_fdt_spi_i2c_driver_cells() {
        // The stock-kernel driver cells the modules fixture boots rely
        // on (boot-proven absences): spi-bcm2835 fails probe with
        // "could not get clk" without `clocks`, i2c-bcm2835 logs
        // "Could not read clock-frequency property" without it, and
        // /dev/spidev0.0 needs a spidev child + cs-gpios CE0.
        let blob = build_fdt(Model2835::ZeroW, 448 << 20, "console=ttyAMA0", Some((0x200_0000, 0x210_0000)));
        let root = emu_core::fdt::Node::parse(&blob).unwrap();
        let soc = root.children.iter().find(|c| c.name == "soc").unwrap();
        fn child<'a>(n: &'a emu_core::fdt::Node, name: &str) -> &'a emu_core::fdt::Node {
            n.children.iter().find(|c| c.name == name).unwrap()
        }
        let spi = child(soc, "spi0@7e204000");
        assert!(spi.prop("clocks").is_some(), "spi0 clocks");
        let cs = spi.prop("cs-gpios").unwrap();
        assert_eq!(cs.len(), 12, "cs-gpios = <gpio 8 1>");
        let cs8 = u32::from_be_bytes(cs[4..8].try_into().unwrap());
        assert_eq!(cs8, 8, "CE0 is GPIO8");
        let dev = child(spi, "spidev@0");
        assert_eq!(dev.prop("compatible").unwrap(), b"spidev\0");
        assert_eq!(dev.prop("reg").unwrap(), &[0, 0, 0, 0]);
        for name in ["i2c0@7e205000", "i2c1@7e804000"] {
            let p = child(soc, name).prop("clock-frequency").unwrap();
            assert_eq!(u32::from_be_bytes(p.try_into().unwrap()), 100_000, "{name} clock-frequency");
        }
        assert!(child(soc, "gpio@7e200000").prop("phandle").is_some(), "gpio phandle for cs-gpios");
    }

    #[test]
    fn pi1_firmware_sections_follow_the_model() {
        use bcm2711::boot::parse_config;
        // Zero W: [pi0] and [pi0w] apply, [pi1] does not (later lines win in
        // an applying section, so cmdline from [pi0] replaces the default).
        let zw = Model2835::ZeroW.firmware();
        let c = parse_config("[pi1]\nkernel=a.img\n[pi0w]\nkernel=b.img\n[pi0]\ncmdline=c.txt\n[all]\n", &zw);
        assert_eq!((c.kernel.as_str(), c.cmdline.as_str()), ("b.img", "c.txt"));
        // Plain Zero: [pi0w] does not apply.
        let z = Model2835::Zero.firmware();
        assert_ne!(parse_config("[pi0w]\nkernel=b.img\n", &z).kernel, "b.img");
        assert_eq!(parse_config("[pi0]\nkernel=b.img\n", &z).kernel, "b.img");
        // 1B+: [pi1] applies, the Zero sections do not; kernel.img is the
        // firmware's default 32-bit kernel (no kernel= line needed).
        let b = Model2835::Pi1BPlus.firmware();
        assert_eq!(parse_config("[pi1]\nkernel=b.img\n[pi0]\nkernel=c.img\n", &b).kernel, "b.img");
        assert_eq!(b.kernels, ["kernel.img"]);
        assert!(b.kernel32_default && !b.arm64_default && !b.kms && !b.audio);
        assert_eq!(parse_config("", &b).kernel, "kernel.img");
    }

    #[test]
    fn pi1_snapshot_round_trip_keeps_cpu_ram_and_bme280() {
        let mut m = Machine2835::new(Model2835::ZeroW, 64 << 20);
        m.load(0x1000, &[1, 2, 3, 4]).unwrap();
        m.cpus[0].r[5] = 0xdead_beef;
        m.cpus[0].r[15] = 0x8000;
        m.soc.uart.push_rx(b'x');
        // the BME280's register pointer on BSC1, as the driver leaves it
        m.soc.mmio_write(BSC1 + BSC_A, 0x76, 4).unwrap();
        m.soc.mmio_write(BSC1 + BSC_DLEN, 1, 4).unwrap();
        m.soc.mmio_write(BSC1 + BSC_C, 1 << 7, 4).unwrap();
        m.soc.mmio_write(BSC1 + BSC_FIFO, 0xd0, 4).unwrap();
        let snap = m.save().unwrap();
        // mutate everything the snapshot must bring back
        m.load(0x1000, &[9, 9, 9, 9]).unwrap();
        m.cpus[0].r[5] = 0;
        m.cpus[0].r[15] = 0x2000;
        let mut n = Machine2835::new(Model2835::ZeroW, 64 << 20);
        n.restore(&snap).unwrap();
        assert_eq!(&n.soc.ram[0x1000..0x1004], &[1, 2, 3, 4]);
        assert_eq!(n.cpus[0].r[5], 0xdead_beef);
        assert_eq!(n.cpus[0].r[15], 0x8000);
        assert_eq!(n.soc.uart.read(0x00), b'x' as u32, "queued PL011 RX byte survives"); // DR
        // chip-id read on the restored BSC1 (pointer restored to 0xd0)
        n.soc.mmio_write(BSC1 + BSC_S, 1 << 1, 4).unwrap();
        n.soc.mmio_write(BSC1 + BSC_DLEN, 1, 4).unwrap();
        n.soc.mmio_write(BSC1 + BSC_C, (1 << 7) | 1, 4).unwrap();
        assert_eq!(n.soc.mmio_read(BSC1 + BSC_FIFO).unwrap(), 0x60, "BME280 chip id after restore");
        // a snapshot of another model (or another RAM size) is refused, not misloaded
        let mut other = Machine2835::new(Model2835::Pi1BPlus, 64 << 20);
        assert!(other.restore(&snap).is_err(), "model mismatch refused");
        let mut bigger = Machine2835::new(Model2835::ZeroW, 128 << 20);
        assert!(bigger.restore(&snap).is_err(), "RAM mismatch refused");
        assert!(n.restore(b"not a snapshot").is_err());
    }

    /// A write-through disk (`--sd-persist`): its writes are in the image, so
    /// a snapshot over it is refused rather than silently losing them.
    struct PersistDisk;
    impl emu_core::disk::Disk for PersistDisk {
        fn sectors(&self) -> u64 { 2048 }
        fn read(&mut self, _lba: u64, out: &mut [u8]) { out.fill(0); }
        fn write(&mut self, _lba: u64, _data: &[u8]) {}
        fn snapshots_disk(&self) -> bool { false }
    }

    #[test]
    fn pi1_snapshot_refuses_a_persist_card() {
        let mut m = Machine2835::new(Model2835::ZeroW, 64 << 20);
        m.soc.sd = Sdhost::new(Some(Box::new(PersistDisk)));
        let e = m.save().unwrap_err();
        assert!(e.contains("--sd-persist"), "{e}");
    }
}
