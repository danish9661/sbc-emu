//! BCM2835-style SPI0 master (Linux `spi-bcm2835`) and a Microchip MCP3008 10-bit ADC on CE0.
//!
//! Bytes written to the FIFO while TA is set are shifted through the selected device at once
//! (full duplex), the received byte appears in the RX FIFO. Chip select comes from the GPIO
//! controller (the driver drives CE0/CE1 as GPIO8/GPIO7, `cs-gpios` in the device tree).
use std::collections::VecDeque;

const CS_CLEAR: u32 = 3 << 4;
const CS_TA: u32 = 1 << 7;
const CS_INTD: u32 = 1 << 9;
const CS_INTR: u32 = 1 << 10;
const CS_DONE: u32 = 1 << 16;
const CS_RXD: u32 = 1 << 17;
const CS_TXD: u32 = 1 << 18;
const CS_RXR: u32 = 1 << 19;
const CS_RXF: u32 = 1 << 20;

pub struct Spi {
    cs: u32,
    clk: u32,
    dlen: u32,
    rx: VecDeque<u8>,
    pub adc: Mcp3008,
    /// Optional host reply bytes (cycled on CE0). Empty keeps the MCP3008.
    host_reply: Vec<u8>,
    host_pos: usize,
    /// Bytes sent in the current CE0 transaction and completed captures.
    tx: Vec<u8>,
    captures: Vec<Vec<u8>>,
}

impl Default for Spi {
    fn default() -> Self { Self::new() }
}

impl Spi {
    pub fn new() -> Self { Spi { cs: 0x0004_1000, clk: 0, dlen: 0, rx: VecDeque::new(), adc: Mcp3008::new(),
        host_reply: Vec::new(), host_pos: 0, tx: Vec::new(), captures: Vec::new() } }

    /// Install generic reply bytes for CE0 (empty = stock MCP3008).
    pub fn host_reply(&mut self, bytes: &[u8]) { self.host_reply = bytes.to_vec(); self.host_pos = 0; }

    /// Drain captured CE0 transactions (bytes the guest shifted out).
    pub fn take_captures(&mut self) -> Vec<Vec<u8>> { std::mem::take(&mut self.captures) }

    fn status(&self) -> u32 {
        let mut s = self.cs & 0x0000_ffff | CS_TXD;
        if self.cs & CS_TA != 0 { s |= CS_DONE; }
        if !self.rx.is_empty() { s |= CS_RXD; }
        if self.rx.len() >= 48 { s |= CS_RXR; }
        if self.rx.len() >= 64 { s |= CS_RXF; }
        s
    }

    pub fn irq(&self) -> bool {
        let s = self.status();
        (self.cs & CS_INTD != 0 && s & CS_DONE != 0) || (self.cs & CS_INTR != 0 && s & CS_RXR != 0)
    }

    pub fn read(&mut self, off: u64) -> u32 {
        match off {
            0x00 => self.status(),
            0x04 => self.rx.pop_front().unwrap_or(0) as u32,
            0x08 => self.clk,
            0x0c => self.dlen,
            _ => 0,
        }
    }

    /// `ce0`: chip-select 0 is asserted (GPIO8 low).
    pub fn write(&mut self, off: u64, v: u32, ce0: bool) {
        match off {
            0x00 => {
                if v & (1 << 5) != 0 { self.rx.clear(); }
                let was_ta = self.cs & CS_TA != 0;
                self.cs = v & !CS_CLEAR;
                // Linux clears TA at the end of every transfer (including
                // CE1); flush the captured bytes there, not only on CE0
                // release in the machine.
                if was_ta && self.cs & CS_TA == 0 && !self.tx.is_empty() {
                    self.captures.push(std::mem::take(&mut self.tx));
                    if self.captures.len() > 4096 { self.captures.drain(..2048); }
                }
            }
            0x04 => {
                let active = self.cs & CS_TA != 0;
                let rx = if active {
                    // CE0 keeps the stock MCP3008 behaviour; CE1 (or any other
                    // selected device) uses the generic host reply when set.
                    let out = if ce0 && self.host_reply.is_empty() {
                        self.adc.exchange(v as u8)
                    } else if !self.host_reply.is_empty() {
                        let b = self.host_reply[self.host_pos % self.host_reply.len()];
                        self.host_pos = (self.host_pos + 1) % self.host_reply.len();
                        b
                    } else { 0xff };
                    self.tx.push(v as u8);
                    out
                } else { 0xff };
                if self.cs & CS_TA != 0 { self.rx.push_back(rx); }
            }
            0x08 => self.clk = v,
            0x0c => self.dlen = v,
            _ => {}
        }
    }

    /// CE0 released: the device's transaction ends.
    pub fn deselect(&mut self) {
        self.adc.reset();
        if !self.tx.is_empty() {
            self.captures.push(std::mem::take(&mut self.tx));
            if self.captures.len() > 4096 { self.captures.drain(..2048); }
        }
    }

    /// Snapshot state (the boards whose snapshot layout includes SPI0 call
    /// this; the Pi 4's does not, so this is new state, not a layout change
    /// there). The ADC's channel voltages and VREF are configuration the
    /// restoring machine constructs identically (`Spi::new`), so only the
    /// bit-serial transaction state is saved; the generic host reply is
    /// saved whole, position included.
    pub fn save_state(&self, w: &mut emu_core::snap::W) {
        w.tag("spi0-v1");
        for v in [self.cs, self.clk, self.dlen] { w.u32(v); }
        w.bytes(&self.rx.iter().copied().collect::<Vec<u8>>());
        w.u8(self.adc.state); w.u8(self.adc.cmd);
        w.bytes(&self.adc.out.iter().map(|&b| b as u8).collect::<Vec<u8>>());
        w.bytes(&self.host_reply); w.u64(self.host_pos as u64);
        w.bytes(&self.tx);
        w.u64(self.captures.len() as u64);
        for c in &self.captures { w.bytes(c); }
    }

    pub fn load_state(&mut self, r: &mut emu_core::snap::R) -> Result<(), emu_core::snap::SnapError> {
        r.tag("spi0-v1")?;
        for v in [&mut self.cs, &mut self.clk, &mut self.dlen] { *v = r.u32()?; }
        self.rx = r.bytes()?.iter().copied().collect();
        self.adc.state = r.u8()?; self.adc.cmd = r.u8()?;
        self.adc.out = r.bytes()?.iter().map(|&b| b != 0).collect();
        self.host_reply = r.bytes()?.to_vec(); self.host_pos = r.u64()? as usize;
        self.tx = r.bytes()?.to_vec();
        self.captures.clear();
        for _ in 0..r.u64()? { self.captures.push(r.bytes()?.to_vec()); }
        Ok(())
    }
}

/// MCP3008: 8-channel 10-bit ADC. Bit-serial: wait for the start bit, take SGL/DIFF and D2..D0,
/// spend one clock sampling, output a null bit, then B9..B0 (MSB first).
pub struct Mcp3008 {
    /// channel inputs in volts (VREF = 3.3 V)
    pub volts: [f64; 8],
    pub vref: f64,
    state: u8, // 0 waiting for start, 1..=4 command bits, 5 output
    cmd: u8,
    out: VecDeque<bool>,
}

impl Mcp3008 {
    pub fn new() -> Self { Mcp3008 { volts: [0.0, 0.825, 1.65, 2.475, 3.3, 0.0, 0.0, 0.0], vref: 3.3, state: 0, cmd: 0, out: VecDeque::new() } }

    pub fn reset(&mut self) { self.state = 0; self.cmd = 0; self.out.clear(); }

    pub fn code(&self, ch: usize) -> u16 { ((self.volts[ch] / self.vref).clamp(0.0, 1.0) * 1023.0).round() as u16 }

    fn bit(&mut self, din: bool) -> bool {
        let dout = self.out.pop_front().unwrap_or(false);
        match self.state {
            0 => if din { self.state = 1; self.cmd = 0; },
            1..=4 => {
                self.cmd = (self.cmd << 1) | din as u8;
                self.state += 1;
                if self.state == 5 {
                    let single = self.cmd & 0x8 != 0;
                    let ch = (self.cmd & 7) as usize;
                    // differential: CH(2k) - CH(2k+1) (or swapped), clamped at 0
                    let code = if single { self.code(ch) } else {
                        let (p, n) = (ch & !1 | (ch & 1), ch ^ 1);
                        (((self.volts[p] - self.volts[n]) / self.vref).clamp(0.0, 1.0) * 1023.0).round() as u16
                    };
                    self.out.push_back(false); // sampling clock
                    self.out.push_back(false); // null bit
                    for b in (0..10).rev() { self.out.push_back(code >> b & 1 != 0); }
                }
            }
            _ => {}
        }
        dout
    }

    fn exchange(&mut self, tx: u8) -> u8 {
        let mut rx = 0u8;
        for b in (0..8).rev() { rx |= (self.bit(tx >> b & 1 != 0) as u8) << b; }
        rx
    }
}

impl Default for Mcp3008 {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mcp3008_matches_linux_mcp320x_framing() {
        // mcp320x: tx = start<<6 | single<<5 | ch<<2, then two bytes read: rx0<<2 | rx1>>6
        let mut a = Mcp3008::new();
        for ch in 0..8u8 {
            a.reset();
            let _ = a.exchange((1 << 6) | (1 << 5) | (ch << 2));
            let r0 = a.exchange(0);
            let r1 = a.exchange(0);
            let v = ((r0 as u16) << 2) | (r1 as u16 >> 6);
            assert_eq!(v, a.code(ch as usize), "channel {ch}");
        }
        assert_eq!(a.code(4), 1023);
        assert_eq!(a.code(2), 512);
    }
}
