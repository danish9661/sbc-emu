//! Raspberry Pi 4B (BCM2711) machine: four Cortex-A72 cores, RAM, GIC-400 and the peripherals.
//! Peripherals sit at their "low peripheral mode" ARM physical addresses (0xfc00_0000+), as the
//! Pi 4 firmware sets up by default. Only what the reduced device tree (`fdt.rs`) describes is
//! modelled; everything else in the peripheral window reads as zero and is logged once.
pub mod boot;
pub mod dma;
pub mod dwc2;
pub mod fat;
pub mod fdt;
pub mod genet;
pub mod gic;
pub mod gpio;
pub mod i2c;
pub mod mailbox;
pub mod periph;
pub mod png;
pub mod sdhci;
pub mod spi;
pub mod wifi;
pub mod machine;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod mt;
pub use peripherals::pl011;
pub mod pcie;
pub mod i2s;
pub mod bluetooth;
pub mod vc4;
/// USB devices (keyboard, tablet, storage, camera), shared with the other boards.
pub use emu_core::usb as usbdev;
pub mod xhci;

pub use machine::{CoreState, Machine, Stop};

thread_local! {
    /// Ethernet MAC published in the generated device tree (the firmware
    /// would copy the board's OTP MAC here). The CLI sets it per run
    /// (`--mac`) so concurrent guests on a shared gateway room pool get
    /// distinct DHCP leases; host-side only, never part of a snapshot.
    static ETH_MAC: std::cell::Cell<[u8; 6]> = const { std::cell::Cell::new([0x02, 0x5b, 0xc0, 0x00, 0x00, 0x01]) };
}

/// Set the Ethernet MAC the next generated Pi 4 device tree carries.
pub fn set_eth_mac(mac: [u8; 6]) { ETH_MAC.with(|m| m.set(mac)); }

/// The Ethernet MAC the generated device tree currently carries.
pub fn eth_mac() -> [u8; 6] { ETH_MAC.with(|m| m.get()) }
