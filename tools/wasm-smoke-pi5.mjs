// Headless check of the Raspberry Pi 5 in the browser build: boots web/wasm/sbc-emu.wasm the way
// web/worker.js does for os 'pi5' (stock kernel_2712 Image, bcm2712-rpi-5-b.dtb, BusyBox
// initramfs from scripts/pi5-kernel.txt), waits for the shell on the debug UART (ttyAMA10),
// checks the board identity, runs on all four cores, reboots (restart path) and reports times.
//   node tools/wasm-smoke-pi5.mjs [seconds] [dir]     (dir: cache/pi5: Image, bcm2712-rpi-5-b.dtb,
//       initramfs.cpio — mkinitramfs --board pi5, see scripts/pi5-kernel.txt)
//   SBC_WASM=path        another wasm build (default web/wasm/sbc-emu.wasm)
//   SBC_RAM_MB=n         guest RAM (default 512)
//   SBC_JIT=0            interpreter only; SBC_PROGRESS=1 reports every 10 s
//   SBC_SD=path      SD-boot mode: sbc_boot_pi5_sd(ramMb, sectors of that image file:
//       firmware-style config.txt/kernel_2712.img read through sbc_disk_read from the
//       file, as web/worker.js os 'pi5-sd-file' does for a chosen card; the image is
//       scripts/pi5-sd-fixture.sh's output) instead of the direct kernel/dtb/initrd boot.
//   SBC_GW=ws://host:port/api/network-gateway
//       gateway-bridge mode (the FEATURES.md Pi 5 browser row): sbc_net_mode(5) (Ethernet +
//       pure-L2 bridge) before boot and the sbc_net_frame import forwards raw frames over a
//       WebSocket to that gateway (an isolated room per run, as worker.js), then the guest
//       DHCPs a 192.168.4.x lease from it and pings it (scripts/pi5-gateway-net.txt).
//       Without SBC_GW the import forwards nothing and the guest keeps its isolated network.
import fs from 'node:fs';

let ex, jitFree = [], jitUsed = new Set();
function jitCompile(ptr, len) {
  ptr >>>= 0;
  const t = ex.__indirect_function_table;
  const mod = new WebAssembly.Module(new Uint8Array(ex.memory.buffer).slice(ptr, ptr + len));
  const inst = new WebAssembly.Instance(mod, { env: { memory: ex.memory, table: t } });
  const idx = jitFree.length ? jitFree.pop() : t.grow(1);
  t.set(idx, inst.exports.f); jitUsed.add(idx); return idx;
}
function jitReset() { const t = ex.__indirect_function_table; for (const i of jitUsed) { t.set(i, null); jitFree.push(i); } jitUsed.clear(); }

// ---- gateway bridge (only with SBC_GW): the worker.js netFrame pattern in Node ----
const gwUrl = process.env.SBC_GW || null;
let netSock = null, netReady = false;
const netIngress = [];
const netStats = { sent: 0, received: 0 };
function netFrame(n, framesPtr) {
  const mi = () => new Uint8Array(ex.memory.buffer);
  if (n > 0 && netSock && netReady) {
    const m = mi(); let p = framesPtr >>> 0;
    for (let i = 0; i < n; i++) {
      const len = m[p] | (m[p + 1] << 8); p += 2;
      try { netSock.send(m.slice(p, p + len)); netStats.sent++; } catch (e) { break; }
      p += len;
    }
  }
  let got = 0, dst = framesPtr >>> 0, room = 64 * 1024;
  const m = mi();
  while (netIngress.length && got < 256) {
    const f = netIngress[0];
    if (2 + f.length > room) break;
    m[dst] = f.length & 0xff; m[dst + 1] = (f.length >> 8) & 0xff;
    m.set(f, dst + 2);
    dst += 2 + f.length; room -= 2 + f.length; got++; netStats.received++;
    netIngress.shift();
  }
  return dst - (framesPtr >>> 0);
}
async function openGateway() {
  const room = `pi5-${Date.now().toString(36)}-${Math.floor(Math.random() * 1e6).toString(36)}`;
  netSock = new WebSocket(`${gwUrl}?sessionId=${encodeURIComponent(room)}`);
  netSock.binaryType = 'arraybuffer';
  const opened = new Promise((res) => { netSock.onopen = () => res(); });
  netSock.onmessage = (e) => { if (e.data instanceof ArrayBuffer && netIngress.length < 512) netIngress.push(new Uint8Array(e.data)); };
  netSock.onerror = () => { netReady = false; };
  netSock.onclose = () => { netReady = false; };
  await Promise.race([
    opened,
    new Promise((_, rej) => setTimeout(() => rej(new Error(`timed out connecting to gateway ${gwUrl}`)), 10000)),
  ]);
  netReady = true;
  console.log(`gateway: bridged to ${gwUrl} room ${room}`);
}

const secs = Number(process.argv[2] || 600), dir = process.argv[3] || 'cache/pi5';
const sdPath = process.env.SBC_SD || null;
const sdBuf = sdPath ? fs.readFileSync(sdPath) : null;
// sbc_disk_read(lba, count, out): copy whole sectors of the SD image into wasm memory
// (zero-filled past its end; the WebDisk overlay in Rust applies guest writes over this).
function diskRead(lba, count, ptr) {
  if (!sdBuf) return;
  const off = Math.round(lba) * 512, len = count * 512;
  const m = new Uint8Array(ex.memory.buffer);
  const part = sdBuf.subarray(off, off + len);
  m.set(part, ptr >>> 0);
  if (part.length < len) m.fill(0, (ptr >>> 0) + part.length, (ptr >>> 0) + len);
}
const { instance } = await WebAssembly.instantiate(fs.readFileSync(process.env.SBC_WASM ?? 'web/wasm/sbc-emu.wasm'),
  { env: { sbc_disk_read: diskRead, sbc_jit_compile: jitCompile, sbc_jit_reset: jitReset, sbc_host_now_ms: () => performance.now(), sbc_net_frame: netFrame } });
ex = instance.exports;
const mem = () => new Uint8Array(ex.memory.buffer);
const load = (f) => { const b = fs.readFileSync(f); const p = ex.sbc_alloc(b.length) >>> 0; mem().set(b, p); return [p, b.length]; };
// the page sets the net mode before the machine is built (worker.js), so the
// RP1 Ethernet carries external+bridge from its first frame in gateway mode
if (gwUrl) { ex.sbc_net_mode(5); await openGateway(); }
if (sdPath) {
  if (typeof ex.sbc_boot_pi5_sd !== 'function') throw new Error('this wasm build has no sbc_boot_pi5_sd');
  const r = ex.sbc_boot_pi5_sd(Number(process.env.SBC_RAM_MB ?? 512), sdBuf.length / 512);
  if (r !== 0) throw new Error(`SD boot setup failed (${r})`);
} else {
  const [kp, kl] = load(`${dir}/Image`), [dp, dl] = load(`${dir}/bcm2712-rpi-5-b.dtb`), [ip, il] = load(`${dir}/initramfs.cpio`);
  if (ex.sbc_boot_pi5(Number(process.env.SBC_RAM_MB ?? 512), kp, kl, dp, dl, ip, il, 0, 0) !== 0) throw new Error('boot setup failed');
}
console.log(`board ${ex.sbc_board()} (pi5), jit`, process.env.SBC_JIT === '0' ? (ex.sbc_jit(0), 'off') : (ex.sbc_jit(1) ? 'on' : 'unavailable'));
if (process.env.SBC_JIT_HOT) ex.sbc_jit_hot(Number(process.env.SBC_JIT_HOT));

const t0 = performance.now(), wall = () => (performance.now() - t0) * 1e6;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const steps = gwUrl ? [
  ['pi5#', String.raw`printf '#!/bin/sh\n[ "$1" = bound ] && ip addr add $ip/$mask dev $interface && ip route add default via $router && echo nameserver $router > /etc/resolv.conf\nexit 0\n' > /tmp/dhcp; chmod +x /tmp/dhcp; echo DHCPSETUP_$((6*7))` + '\r'],
  ['DHCPSETUP_42', 'ip link set eth0 up; sleep 2; udhcpc -i eth0 -n -q -t 5 -s /tmp/dhcp >/dev/null 2>&1; ip -4 addr show eth0 | grep inet; ip route | grep default; echo DHCP_DONE-$((6*7))\r'],
  ['DHCP_DONE-42', 'GW=$(ip route | awk \'/default/{print $3}\'); echo GW_$GW; ping -c 3 $GW; echo PING_RC=$?; echo DONE2-$((6*7))\r'],
  ['DONE2-42', 'nslookup example.com; echo NS_RC=$?; echo DONE3-$((6*7))\r'],
  ['DONE3-42', null],
] : [
  ['pi5#', String.raw`echo MODEL_$(tr -d '\0' < /proc/device-tree/model | tr ' ' _)` + '\r'],
  ['MODEL_Raspberry_Pi_5_Model_B_Rev_1.0', String.raw`echo CPUS_$(nproc) $(grep -c 'CPU part.*: 0xd0b' /proc/cpuinfo | sed 's/^/A76_/') PAGE_$(awk '/KernelPageSize/ { print $2; exit }' /proc/self/smaps)K` + '\r'],
  ['CPUS_4 A76_4 PAGE_16K', String.raw`for i in 1 2 3 4; do (n=0; while [ $n -lt 20000 ]; do n=$((n+1)); done) & done; wait; printf 'PAR_%s' OK; echo` + '\r'],
  ['PAR_OK', 'reboot -f\r'],
  ['Booting Linux on physical CPU', null],
  ['pi5#', String.raw`printf 'REBOOT_%s' OK; echo` + '\r'],
  ['REBOOT_OK', null],
];
let uart = '', seen = 0, step = 0, pending = [], lastProgress = 0;
const marks = [];
let stopped = false;
while (performance.now() - t0 < secs * 1000 && step < steps.length) {
  while (pending.length && ex.sbc_uart_room()) ex.sbc_uart_in(pending.shift());
  const r = ex.sbc_run(2_000_000, wall());
  const n = ex.sbc_uart_take();
  if (n) { const s = new TextDecoder().decode(mem().slice(ex.sbc_uart_ptr() >>> 0, (ex.sbc_uart_ptr() >>> 0) + n)); uart += s; process.stdout.write(s); }
  const [want, send] = steps[step];
  const at = uart.indexOf(want, seen);
  if (at >= 0) {
    seen = at + want.length;
    marks.push(`${want}: ${((performance.now() - t0) / 1000).toFixed(1)} s wall, ${(ex.sbc_insns() / 1e9).toFixed(2)} G insns, guest ${(ex.sbc_now_ns() / 1e9).toFixed(2)} s`);
    if (send) pending.push(...Buffer.from(send));
    step++;
  }
  if (process.env.SBC_PROGRESS && performance.now() - lastProgress > 10000) {
    lastProgress = performance.now();
    console.error(`[${((lastProgress - t0) / 1000).toFixed(0)} s] ${(ex.sbc_insns() / 1e9).toFixed(2)} G insns, guest ${(ex.sbc_now_ns() / 1e9).toFixed(1)} s, pc ${ex.sbc_stop_pc().toString(16)}, ${ex.sbc_jit_blocks()} blocks`);
  }
  if (r === 2) { console.log('\nstopped', ex.sbc_stop_kind(), ex.sbc_stop_pc().toString(16), (ex.sbc_stop_insn() >>> 0).toString(16)); stopped = true; break; }
  if (r === 1) { await sleep(Math.min(ex.sbc_wait_ms(), 5)); ex.sbc_wake(wall()); }
}
const el = (performance.now() - t0) / 1000;
const lease = uart.match(/inet (192\.168\.4\.\d+)\/24/)?.[1];
const gwOk = !gwUrl || (!!lease && netStats.sent > 0 && netStats.received > 0);
const pass = step === steps.length && !stopped && gwOk;
const hwm = fs.readFileSync('/proc/self/status', 'utf8').match(/^VmHWM:\s+(\d+) kB/m)?.[1];
console.log(`\n--- ${pass ? 'PASS' : 'INCOMPLETE'}: pi5${sdPath ? ' sd' : ''}${gwUrl ? ' gateway' : ''}, wall ${el.toFixed(1)} s, ${(ex.sbc_insns() / 1e9).toFixed(2)} G insns (${(ex.sbc_insns() / el / 1e6).toFixed(0)} MIPS), ${ex.sbc_jit_blocks()} blocks compiled, guest ${(ex.sbc_now_ns() / 1e9).toFixed(2)} s, node VmHWM ${hwm ? `${(hwm / 1024).toFixed(0)} MiB (${hwm} KiB)` : 'n/a'}`);
for (const m of marks) console.log('  ' + m);
if (gwUrl) console.log(`  gateway lease ${lease ?? 'none'}, frames sent ${netStats.sent}, received ${netStats.received}`);
if (netSock) { try { netSock.close(); } catch { /* already closed */ } }
process.exit(pass ? 0 : 1);
