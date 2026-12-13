# OpenHW integration status — snapshot at STOP (2026-12-12)

Halt state: all work stopped on user directive. No gateway/endpoint/vite/cargo/boot
processes of this session are running (verified: nothing listening on :5109/:5110/
:18080/:5227, curl to :5109 and :18080 fails; unrelated processes belonging to other
agents — unified gateway on its default port, wt-uno vite/build — were left untouched).
Nothing is pushed from this session. Main integrates; idle until main says resume.

## 1. HEAD commits per repo (verified locally 2026-12-12)

| Repo / worktree | Branch | HEAD | Tree |
|---|---|---|---|
| Engine `wt-sbc-eng` (sbc-emu) | `test/sbc-internet` | `8c74b7e` wipcheckpoint(pi1): BCM2835 boots to busybox shell (parent `b9a8d63`) | clean |
| Gateway `wt-sbc-gw` | `test/sbc-internet` = `main` = `origin/main` | `91a8fda` docs(features): RSS under load 24-36MB | clean |
| Frontend `wt-sbc-net` | `test/sbc-internet` | `501863aa` Merge md (Pico integration) into test/sbc-internet; `md` = `93a817ca` | clean |

Engine history on `test/sbc-internet` (newest first): `8c74b7e`, `b9a8d63`
(pi1 DTB/initrd), `12d29ad` (pi1 CLI/sbc-machine/gdb), `6dd8f91` (pi1 skeleton),
`d5f5f49` (zero-v1 scoping), `cb7b356` (wasm uart_inject dispatch fix).
Gateway history: `91a8fda`, `7d1e84a` (forward-listener close), `c63f28d`
(WS cap + DHCP rate limit), `125f6fd` (DNS64 TXID restore), `fce38fa`,
`b89044e` (isolated sbc- rooms).
Frontend history near HEAD: `501863aa`, `53904234`, `d1c73182`, `7869e9ea`
(wasm mirror), `007e995d` (pi3 snapshot+e2e), `2f646bb6` (pi3 runner),
`c991ef5b` (rp4 selector), `e5f25fc7`, `7ccbf157` (merge md microbit).

## 2. Integrated status (precise)

- **Gateway — merged and pushed.** `91a8fda` is `main`, is `test/sbc-internet`,
  and is on `origin/main` (local ref verified). This is the only repo whose
  `main` received this round's work.
- **Engine — ff-merged locally only, push auth-blocked.** Local `main` =
  `d5f5f49` (contains `cb7b356` uart_inject fix + `d5f5f49` zero-v1 scoping);
  `origin/main` is still `46bf006`. sbc-emu upstream push is auth-blocked
  regardless of this round. Pi1 commits `6dd8f91`, `12d29ad`, `b9a8d63`,
  `8c74b7e` exist **only** on `test/sbc-internet` — not in local `main`.
- **Frontend — selector/Pi3 NOT yet merged into `md`.** `7ccbf157`
  ("Merge md (microbit integration 068a345a) into test/sbc-internet") **is**
  an ancestor of both `test/sbc-internet` HEAD (`501863aa`) and `md`
  (`93a817ca`). The RPi 4B selector commit `c991ef5b`, Pi3 snapshot commits
  `007e995d`/`2f646bb6`, and wasm-mirror commit `7869e9ea` are ancestors of
  `test/sbc-internet` HEAD only — **not** ancestors of `md` (the FE repo has
  no local `main`). Main performs that merge; do not merge `md` into the FE
  branch mid-round.

## 3. Working & proven (test/log evidence on record)

- **Native + browser gateway bridge:** DHCP lease `192.168.4.2`, real DNS
  answers, HTTP 577 B fetch, ping `1.1.1.1`, dual-session isolation,
  lease release, gateway-down fallback to isolated local net, throughput
  ~0.65 MB/s (guest-bound). Gateway `sbc-` sessions are isolated rooms
  (own VN, DHCP stride 16, own IPv6 prefix) — shared-VN cross-session ping
  was disproven empirically in local mode and fixed at the gateway layer.
- **IPv6 / DNS64 / NAT64:** per-session `fd00:1x::/64` RA/RDNSS/NS/echo,
  DNS64 synthesis + passthrough (fixes: `dnsServerAddr` port normalization,
  guest TXID restore on all passthrough paths), NAT64 TCP/UDP/ICMP. Guest
  SLAAC `fd00:10::5b:c0ff:fe00:1/64`, ping6 `fe80::1`/`fd00:10::1` OK,
  `nslookup` AAAA RC=0.
- **Shipped HTTPS:** product fixture guest `httpsget` RC=0,
  `Verify return code: 0 (ok)` from clean boot. Path is OpenSSL in the
  fixture + tiny static SNTP client (guest clock starts at epoch; BusyBox
  wget/TLS cannot verify this chain class) — see
  `scripts/pi4-gateway-fixture.sh`.
- **Integration (native Pi4 fixture guest):** BME280 values POSTed over IPv4
  and NAT64-IPv6 literal (server received both; temp 21500.000 and humidity
  48208.984 exact, pressure model-scaled 172.216), fetch `{"angle":123}` →
  guest GPIO533=1 (host log GPIO21), display text screenshot diff 658 px
  bbox (0,402,151,432).
- **Security/robustness:** gateway WS read-limit 16384 B
  (`TestOversizeGuestFrameClosesClient`), per-client DHCP rate limit 20/10 s
  (`TestDHCPRateLimitPerClient`), forward listeners closed on lease release,
  UDP-proxy dead-socket exit, 96/128-bit session IDs.
- **Browser e2e:** `sbc-gateway.spec.js` PASS; Explorer nested-tree e2e PASS
  (nested `lib/` delivery proven in-guest, UF2 badge/no-open, dotfile toggle,
  verdict pass:true, per-cell Chromium RSS abort guard >1 GB);
  `rp4-selector.spec.js` 2 passed; Pi3 snapshot `pi3-sbc.spec.js` PASS.
- **Snapshot boards:** Pi3 snapshot produced natively at shell prompt
  (14.9 MiB, sha256 `e3cc0397…` both mirrors); Pi3 native boot DHCP lease
  `192.168.4.2` + ping RC=0; Zero 2 W boot/USB/GPIO529=1 proven. Engine
  `sbc_uart_inject` Pi4-only bug fixed at engine layer (`cb7b356`); WASM
  rebuilt byte-identical x2 + sha256 table.
- **RSS (measured):** gateway 19 MB idle / 24–36 MB under load; emulator
  159 MB mid-run at `--ram-mb 512`.
- **Pi 1 / Zero W (new, this round):** boots the firmware ARMv6 zImage +
  generated DTB + initramfs to the busybox shell on PL011. Evidence
  `guest-pi1b6.log`: BOOT_EXIT=0, `PI1_OK_42`, `PI1D1-42`,
  `uname` = armv6l Linux 6.18.50+, `/proc/device-tree/model` =
  "Raspberry Pi Zero W", GPIO export → `gpio529`, `VAL=1`, `PI1D2-42`
  (3.07 B insns, 370 IRQs, ~146 s wall for 6.1 s virtual). Root causes fixed
  at their owning layers in `8c74b7e` (+ `arm-a32`): CP15 c7 writes NOP,
  SETEND NOP (LE-only), real-hardware `CTR=0x1D152152` /
  `ID_MMFR0=0x01130003`, DTB at `0x200`, FDT `#address-cells`/memory-reg/
  clock fixes, `0x7e000000` alias fold, systimer IRQs routed as GPU bank1
  bits 0–3 and mailbox as basic bit 1, DT interrupts in `<bank,bit>`
  encoding, GPIO DT base/reg + overall mirror, `serial_input` FIFO pacing.

## 4. Missing features NEXT (prioritized)

1. **Pi1 hardening:** strip or keep-gated the `PI1_TRACE` exception-dump
   instrumentation (env-gated today; its L1 scan is heavy); sdhost probe
   fails `-ENOENT: could not get clk` (DT has no clocks for sdhost — add
   vendor clock phandle or accept: direct boot has no SD); run the
   `--net gateway` clean-rejection cell for Pi1 (code rejects in
   `cli/src/pi1.rs`, cell not yet run); boot `--model zero` and `1b+`
   cells (only `zerow` proven); verify BSC1 address (ours phys
   `0x20504000` vs vendor bus `0x7e804000` — likely wrong); AUX-UART DT
   node absent; confirm the 3079-exception count during boot is benign
   kernel trap traffic, not a masked fault loop.
2. **Palette tile merge** — backend-side (not yet merged; FE duplicate-key
   tab warning is UI-owned/pre-existing, filtered in specs per pi-console
   precedent).
3. **NAT64 ICMP second echo loss** — 1-of-2 received pattern, unfixed.
4. **BME280 pressure model scaling** — temp/humidity exact, pressure is
   model-scaled (172.216 vs guest-intended); decide fix vs document.
5. Known non-claims to preserve: native global IPv6 not routed (WKP/NAT64
   only); rp4b snapshot guest HTTPS = BusyBox TLS only.

## 5. Deferred testing

Component re-test is **deferred until the engine is mature** (user
directive). No component re-test, e2e re-run, or regression pass was run
under this STOP; the proofs in §3 are the pre-halt evidence on record.
`FEATURES.md` ✅ claims remain tied to that evidence only — Pi1 checked
items wait for the resume-step cells in §6.

## 6. Exact resume steps (when main says resume)

1. Re-verify idle ports (`ss`/`curl` :5109, :18080, :5227 down) and
   `free` ≥ 3 GB available before any heavy stage; cargo `-j2`, one guest
   boot at a time.
2. Pi1 cells: `--net gateway` rejection; `--model zero` and `1b+` boots
   (same kernel/initrd, expect shell + model string); GPIO cell on each.
3. Pi1 fixes from §4.1 (trace gating, sdhost clocks, BSC1 address check),
   then re-run the zerow boot script to shell.
4. Regression gate for the shared `arm-a32` changes in `8c74b7e`
   (SETEND/CP15-c7 NOP, ARM1176 preset): `cargo test --workspace`,
   `cargo build --release`, wasm32 check for `sbc-emu-wasm`, plus one Pi4
   and one Pi3 boot each. If WASM output changes, rebuild + byte-identical
   mirrors to both FE copies + sha256 table.
5. Update `FEATURES.md` **only** for cells with fresh boot/test evidence.
6. Commit locally on `test/sbc-internet` per repo; push nothing (engine
   push is auth-blocked; main merges FE `md` and gateway/engine branches).

## 7. Blockers

- **Engine push auth-blocked upstream** (sbc-emu): local `main` (`d5f5f49`)
  and `test/sbc-internet` (`8c74b7e`) cannot reach `origin/main` (`46bf006`)
  from this session. Nothing was pushed this round.
- **FE selector/Pi3 commits not in `md`** (§2) until main merges
  `test/sbc-internet` → `md`.
- **Zero CPU/CP15 fault — resolved, residual risks noted.** The earlier
  exception-loop state (summary-era `pc=0xb0` loop) is superseded by §3's
  boot proof. Root causes were: guessed `ID_MMFR0` failing Linux ARMv6
  detection (`BUG_ON` at `arch/arm/kernel/setup.c:272`), undefined SETEND
  in libc memcpy, ARMv6 CP15 c7 encodings taking UNDEFINED, DTB colliding
  with the low-vector page, FDT cell-count errors, systimer/mailbox IRQ
  misrouting, and unpaced serial input. Residuals: execution core is the
  ARMv7-semantics `arm-a32` core with the `ARM1176JZF_S` preset (v1
  decision, `bcm2837/src/pi1.rs` inside the `bcm2837` crate, no separate
  bcm2835 crate); SETEND is a NOP (LE-only model); `ID_MMFR1..3` modelled
  as zero (no LPAE/MP extensions on ARM1176).
- **Halt:** idle until main says resume. All three trees clean and
  checkpoint-committed (ENG `8c74b7e` + this file; GW/FE already clean).
