//! What snapshots leave out, and why. `snap_struct!` makes every field be saved or skipped; a field
//! that is skipped (or `name: _` where an implementation by hand takes `Self` apart) must be here.
//! It cannot see that an implementation by hand names a field and does not write it, nor into the
//! Pi 4's older `save_state` functions (arm-a64's `Cpu` has its own list of fields next to them).
use std::collections::{BTreeMap, BTreeSet};

const APPROVED: &[(&str, &str, &str)] = &[
    ("allwinner-h3", "Machine", "breakpoints debug_jit jit trace_exceptions trace_from"), // the debugger's; the JIT; debugging output
    ("allwinner-h3", "Soc", "code_watch log_stub_pages"),   // of compiled code; debugging output
    ("arm-a32", "Cpu", "model tlb ram ram_base ram_len ram_phys utlb io jit jit_bus jit_trap chain_until jit_off interp_run jit_disp jit_front el1 el0_exit mt watch"), // the machine's set-up, caches (dropped), what lives during a step, the debugger's
    ("emu-core", "SdCard", "trace"),                        // debugging output
    ("mali400", "Mali400", "logged trace"),                 // debugging output
    ("peripherals", "Gic", "affinities ready"),             // fixed board topology; the takeable SPIs, rebuilt from the lines by `after`
    ("peripherals", "Mcp2518fd", "int_pin"),                // the INT pin, computed again from the registers by `after`
    ("peripherals", "Pe", "cached ready"),                  // cache dropped, takeable SGIs/PPIs rebuilt by the Gic's `after`
    ("peripherals", "Pl330", "log"),                        // debugging output
    ("peripherals", "Xhci", "layout trace"),                // the board's port layout (fixed when it is built); debugging output
    ("midgard", "MaliT760", "trace"),                       // debugging output
    ("rockchip-rk3288", "Dsi", "log"),                      // debugging output
    ("rockchip-rk3288", "DwMmc", "base irq"),               // constants of the board
    ("rockchip-rk3288", "EmmcCard", "trace"),               // debugging output
    ("rockchip-rk3288", "I2s", "capture out"),              // --audio-out, what was recorded
    ("rockchip-rk3288", "Machine", "breakpoints debug_jit jit"), // the debugger's; the JIT
    ("rockchip-rk3288", "Rga", "log"),                      // debugging output
    ("rockchip-rk3288", "Soc", "code_watch display_name display_rotation log_stub_pages"), // of compiled code; the board's set-up; debugging output
    ("rockchip-rk3288", "Vop", "log"),                      // debugging output
    ("rk3588", "Clock", "name"),                            // a constant of the board
    ("rk3588", "Gmac", "dma"),                              // a copy of `regs`' DMA registers, rebuilt by `after`
    ("rk3588", "Gpu", "cost_ns"),                           // always 0 between steps: charged to the core after each one
    ("rk3588", "I2sTdm", "capture out"),                    // --audio-out, what was recorded
    ("rk3588", "Machine", "board breakpoints dtb horizon mt multi"), // the snapshot's board tag (`pack`); the debugger's; the boot's; the run loop's stop for a co-simulation; threads and the choice to use them
    ("rk3588", "Soc", "spi_cs_gpio spi_irq_gpio wire"),     // the board's wiring (the GPIOs that are chip selects, and that SPI devices interrupt on), set when it is built; --net lockstep (its frames taken by the run loop at once)
    ("rk3588", "Spi", "now_ns"),                            // virtual time, set by the machine before each access
    ("rk3588", "Tiler", "bytes primitives"),                // totals of its frames, counted again by `after`
    ("rk3588", "Xhci", "trace"),                            // debugging output
    ("powervr", "Firmware", "trace trace_jobs serve_ddk told_unserved"), // debugging output; SBC_GPU_DDK, read at start, and its one message
    ("powervr", "Gpu", "trace"),                            // debugging output
    ("riscv64", "Hart", "chain_until fetch_off fetch_page id jit_bus jit_fence_seen jit_gen jit_jc jit_lr jit_step jit_tmp jit_ut tlb watch"), // the machine's set-up, caches (dropped), what lives during compiled code, the debugger's
    ("starfive-jh7110", "At24c04", "half"),                 // which half of the EEPROM the address serves: the board's
    ("starfive-jh7110", "Bcm43456", "trace"),               // debugging output
    ("starfive-jh7110", "Bluetooth", "trace"),              // debugging output
    ("starfive-jh7110", "Crg", "assert_off banks status_off"), // constants of the board
    ("starfive-jh7110", "DwMmc", "base fifo_depth irq trace"), // constants of the board; debugging output
    ("starfive-jh7110", "I2s", "capture"),                  // --audio-out, what was recorded
    ("starfive-jh7110", "Machine", "breakpoints jit"),      // the debugger's; the JIT
    ("starfive-jh7110", "Port", "apb cfg irq"),             // constants of the board
    ("starfive-jh7110", "Pwmdac", "capture"),               // --audio-out, what was recorded
    ("starfive-jh7110", "Soc", "audio_source board"),       // --audio-out, which output it records; the board (the snapshot's board name)
    ("starfive-jh7110", "Xhci", "trace"),                   // debugging output
    ("sbc-net", "VirtualNet", "log nat external bridge egress ingress"), // debugging output; host sockets; the external uplink's mode (external, bridge) and its queues (egress, ingress), host-side like the NAT
];

fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { sources(&p, out); } else if p.extension().is_some_and(|x| x == "rs") { out.push(p); }
    }
}

/// If a string, byte-string, char or raw-string literal starts at `s[i]`, the index just past it.
/// A lifetime (`'a`, `'static`) is not a char literal: no `'` follows its first byte.
fn literal_end(s: &[u8], i: usize) -> Option<usize> {
    if i >= s.len() { return None; }
    // Raw strings `r"..."`, `r#"..."#`, `br#"..."#`: no escapes, a `"` alone does not end one.
    if (i == 0 || !(s[i - 1].is_ascii_alphanumeric() || s[i - 1] == b'_')) && matches!(s[i], b'r' | b'b') {
        let mut k = i + usize::from(s[i] == b'b');
        if k < s.len() && s[k] == b'r' {
            let start = k + 1;
            k = start;
            while k < s.len() && s[k] == b'#' { k += 1; }
            if k < s.len() && s[k] == b'"' {
                let hashes = k - start;
                let mut p = k + 1;
                while p < s.len() {
                    if s[p] == b'"' {
                        let (mut q, mut h) = (p + 1, 0);
                        while q < s.len() && s[q] == b'#' && h < hashes { q += 1; h += 1; }
                        if h == hashes { return Some(q); }
                    }
                    p += 1;
                }
                return Some(s.len());
            }
        }
    }
    match s[i] {
        b'"' => {
            let mut j = i + 1;
            while j < s.len() {
                match s[j] { b'\\' => j += 2, b'"' => return Some(j + 1), _ => j += 1 }
            }
            Some(s.len())
        }
        b'\'' if i + 1 < s.len() && s[i + 1] == b'\\' => {
            let mut j = i + 1;
            while j < s.len() {
                match s[j] { b'\\' => j += 2, b'\'' => return Some(j + 1), _ => j += 1 }
            }
            None
        }
        b'\'' if i + 2 < s.len() && s[i + 1] != b'\'' && s[i + 2] == b'\'' => Some(i + 3),
        _ => None,
    }
}

/// `//` comments out, keeping literals whole: a `//` inside a string (`"ws://..."`) is not a comment.
fn strip_line_comments(src: &str) -> String {
    let s = src.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'/' && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' { i += 1; }
        } else if let Some(end) = literal_end(s, i) {
            out.extend_from_slice(&s[i..end]);
            i = end;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// The index of the bracket matching the one at `s[0]`, ignoring brackets inside literals.
fn group_close(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i < b.len() {
        if let Some(end) = literal_end(b, i) { i = end; continue; }
        match b[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => { depth -= 1; if depth == 0 { return Some(i); } }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The text between the brackets that open at `s[0]` (all of `s`, if they never close).
fn group(s: &str) -> &str {
    match group_close(s) { Some(k) => &s[1..k], None => s }
}

fn fields(list: &str) -> impl Iterator<Item = String> + '_ {
    list.split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty())
}

#[test]
fn every_skipped_field_is_approved() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for e in std::fs::read_dir(root).unwrap().flatten() {
        let src = e.path().join("src");
        let krate = e.file_name().to_string_lossy().into_owned();
        // `target` and the like have no src; this workspace's crates do
        if !src.is_dir() || !e.path().join("Cargo.toml").is_file() { continue; }
        let mut files = Vec::new();
        sources(&src, &mut files);
        for f in files {
            if f.ends_with("emu-core/src/snap.rs") { continue; } // the macros themselves
            let text = std::fs::read_to_string(&f).unwrap();
            // without comments and the tests (which may come anywhere), one space between words
            let text = strip_line_comments(&text);
            let mut text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
            while let Some(at) = text.find("#[cfg(test)] mod tests {") {
                let body = at + "#[cfg(test)] mod tests ".len();
                let close = group_close(&text[body..]).unwrap_or_else(|| panic!("{}: `#[cfg(test)] mod tests` at byte {at} never closes (range {body}..{} in {} bytes)", f.display(), text.len(), text.len()));
                let end = body + close + 1;
                assert!(end <= text.len(), "{}: tests range {at}..{end} out of bounds for {} bytes", f.display(), text.len());
                text.replace_range(at..end, "");
            }
            for (at, _) in text.match_indices("snap_struct!") {
                let rest = text[at + "snap_struct!".len()..].trim_start();
                if !rest.starts_with(['(', '{', '[']) { continue; } // named in a text
                let body = group(rest);
                let name = body.split(|c: char| !c.is_alphanumeric() && c != '_').find(|w| !w.is_empty()).unwrap().to_string();
                for (k, _) in body.match_indices("skip") {
                    let list = body[k + "skip".len()..].trim_start();
                    // (a field may be called something with skip in it)
                    if list.starts_with('{') { found.entry((krate.clone(), name.clone())).or_default().extend(fields(group(list))); }
                }
            }
            // by hand: `let Self { .. field: _ .. } = self`, in the impl block before it
            for (at, _) in text.match_indices("let Self {") {
                let body = group(&text[at + "let Self ".len()..]);
                assert!(!body.contains(".."), "{}: `..` hides fields", f.display());
                let header = text[..at].rfind("impl ").map_or("", |k| text[k + 5..].split(" {").next().unwrap());
                let name = header.rsplit([' ', ':']).next().unwrap().to_string();
                for part in fields(body) {
                    // (an attribute may come first)
                    let part = part.rsplit(']').next().unwrap().trim().to_string();
                    if let Some((x, pattern)) = part.split_once(':') {
                        // `_` or a name that says it is not used
                        if pattern.trim().starts_with('_') { found.entry((krate.clone(), name.clone())).or_default().insert(x.trim().to_string()); }
                    }
                }
            }
        }
    }
    let approved: BTreeMap<(String, String), BTreeSet<String>> = APPROVED.iter().map(|(k, t, f)| ((k.to_string(), t.to_string()), f.split(' ').map(str::to_string).collect())).collect();
    for (k, f) in &found {
        let a = approved.get(k).cloned().unwrap_or_default();
        assert!(f.is_subset(&a), "{k:?} skips {:?}: save it, or say in APPROVED why not", f.difference(&a).collect::<Vec<_>>());
    }
    for (k, a) in &approved {
        let f = found.get(k).cloned().unwrap_or_default();
        assert!(a.is_subset(&f), "{k:?}: {:?} is saved after all: take it out of APPROVED", a.difference(&f).collect::<Vec<_>>());
    }
}
