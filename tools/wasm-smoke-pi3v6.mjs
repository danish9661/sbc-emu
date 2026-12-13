// Headless IPv6/DNS64/NAT64 check of a Raspberry Pi 3 family board in the browser build,
// the Pi 5 gateway pattern (tools/wasm-smoke-pi5.mjs: the sbc_net_frame import forwards raw
// frames over a WebSocket to the OpenHW gateway) on the Pi 3 boot path
// (tools/wasm-smoke-rpi3.mjs: sbc_boot_pi3(model, ...), MODELS index 0=3b+ 1=3b 2=3a+ 3=zero2w).
// Guest bytes: the Pi 3 IPv6 fixture (cache/pi3v6: the Pi 4 gateway fixture kernel +
// gateway initramfs, scripts/pi3v6-fixture.sh) — the init DHCPs eth0, forces accept_ra=1
// and prints SBCNET_READY on the mini UART; the shell prompt is `pi4#` (the fixture's PS1).
// Guest legs mirror scripts/pi3v6-{slaac,dns64,nat64,https}.txt, injected over serial:
//   node tools/wasm-smoke-pi3v6.mjs [seconds] [dir]
//   SBC_MODEL=3b+|3b|3a+|zero2w   board (default 3a+; index per bcm2837::Model::ALL)
//   SBC_SCENARIO=diag|slaac|dns64|nat64|https   (default slaac)
//   SBC_GW=ws://127.0.0.1:5041/api/network-gateway   gateway bridge: sbc_net_mode(7) before
//       boot (web/worker.js openNetUplink's pi3-* return: Ethernet bit0 + Wi-Fi bit1 +
//       bridge bit2), the sbc_net_frame import forwards to that gateway in an isolated
//       room per run. Without SBC_GW the guest keeps its isolated network and no frames
//       are forwarded (diag/boot verdicts).
//   SBC_NET_MODE=n   override the mode set before boot (default 7 with SBC_GW, else 0)
//   SBC_WASM=path    wasm build (default web/wasm/sbc-emu.wasm); SBC_JIT=0 interpreter only
// Which network a cell exercises is a property of the model, not the mode: soc.net exists
// only when the model's USB tree has a LAN device (3B+ LAN7800, 3B LAN9500; 3A+ and Zero 2 W
// have none), soc.wifi_net only when Model::wireless() (3B+ and 3A+, CYW43455). sbc_run's
// Pi3 arm pumps both when present. netStats counts frames over the bridge either way.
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
async function openGateway(tag) {
  const room = `${tag}-${Date.now().toString(36)}-${Math.floor(Math.random() * 1e6).toString(36)}`;
  netSock = new WebSocket(`${gwUrl}?sessionId=${encodeURIComponent(room)}`);
  netSock.binaryType = 'arraybuffer';
  const opened = new Promise((res, rej) => { netSock.onopen = () => res(); netSock.onerror = () => rej(new Error('gateway websocket error')); });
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

const MODELS = ['3b+', '3b', '3a+', 'zero2w'];
const modelName = process.env.SBC_MODEL ?? '3a+';
const model = MODELS.indexOf(modelName);
if (model < 0) throw new Error(`SBC_MODEL must be one of ${MODELS.join('|')}`);
const scenario = process.env.SBC_SCENARIO ?? 'slaac';
const secs = Number(process.argv[2] || 600), dir = process.argv[3] || 'cache/pi3v6';
const netMode = Number(process.env.SBC_NET_MODE ?? (gwUrl ? 7 : 0));
// direct boot only: disk reads never happen (sbc_boot_pi3 has no card); stub like the pi5 smoke
function diskRead(lba, count, ptr) { /* no SD card in direct boot */ }
const { instance } = await WebAssembly.instantiate(fs.readFileSync(process.env.SBC_WASM ?? 'web/wasm/sbc-emu.wasm'),
  { env: { sbc_disk_read: diskRead, sbc_jit_compile: jitCompile, sbc_jit_reset: jitReset, sbc_host_now_ms: () => performance.now(), sbc_net_frame: netFrame } });
ex = instance.exports;
const mem = () => new Uint8Array(ex.memory.buffer);
const load = (f) => { const b = fs.readFileSync(f); const p = ex.sbc_alloc(b.length) >>> 0; mem().set(b, p); return [p, b.length]; };
// the page sets the net mode before the machine is built (worker.js pi3 path), so the
// model's networks carry external+bridge from their first frame in gateway mode
ex.sbc_net_mode(netMode);
if (gwUrl) await openGateway(`pi3${model}${scenario}`);
ex.sbc_kms(1280, 720);
{
  const [kp, kl] = load(`${dir}/Image`), [ip, il] = load(`${dir}/initramfs-gateway.cpio`);
  if (ex.sbc_boot_pi3(model, 0, kp, kl, ip, il, 0, 0) !== 0) throw new Error('boot setup failed');
}
console.log(`board ${ex.sbc_board()} (${modelName} idx ${model}), scenario ${scenario}, net_mode ${netMode}, jit`, process.env.SBC_JIT === '0' ? (ex.sbc_jit(0), 'off') : (ex.sbc_jit(1) ? 'on' : 'unavailable'));

// The gateway's ULA prefix is per-gateway-instance (fd00:10::/64 in the native rounds'
// gateway, fd00:4::/64 in the wt-sbc-gw build used here): discover it from the guest's
// own ifconfig/if_inet6 output instead of hardcoding, and ping/DNS that ::1.
const gw6 = (u) => {
  let m = u.match(/inet6 addr: (fd00:[0-9a-f]+::)[0-9a-f:]+\/64 Scope:Global/);
  if (m) return m[1] + '1';
  m = u.match(/^fd00([0-9a-f]{4})[0-9a-f]{24} [0-9a-f]+ 40 00 00\s+eth0/m);
  if (m) return `fd00:${parseInt(m[1], 16).toString(16)}::1`;
  return 'fd00:10::1';
};

// guest legs (scripts/pi3v6-*.txt commands, serial-injected; octal CRLF via printf '%b' as there)
const DONE = (n) => `DONE${n}-42`; // wait string (what the guest's echo prints)
const E = (n) => `DONE${n}-$((6*7))`; // sent text: the tty echoes this form, which never matches DONE(n)
const diagCmd = `cat /proc/device-tree/model; echo; ls /sys/class/net; ifconfig -a; cat /proc/net/if_inet6; cat /tmp/lease; dmesg | grep -iE 'brcm|wlan|smsc|lan7|eth'; echo ${E(1)}\r`;
const leaseDump = `sleep 8; cat /tmp/lease; cat /proc/net/if_inet6; echo ${E(2)}\r`;
const stepsByScenario = {
  diag: [
    ['SBCNET_READY', diagCmd],
    [DONE(1), null],
  ],
  slaac: [
    ['SBCNET_READY', `cat /tmp/lease; cat /proc/net/if_inet6; ifconfig eth0; echo ${E(1)}\r`],
    [DONE(1), leaseDump],
    [DONE(2), (u) => `ping6 -c 2 -W 3 fe80::1; echo P6LL_RC=$?; ping6 -c 2 -W 3 ${gw6(u)}; echo P6ULA_RC=$?; echo ${E(3)}\r`],
    [DONE(3), null],
  ],
  dns64: [
    ['SBCNET_READY', `cat /tmp/lease; cat /proc/net/if_inet6; echo ${E(1)}\r`],
    [DONE(1), leaseDump.replace(`cat /proc/net/if_inet6`, `cat /proc/net/if_inet6`)],
    [DONE(2), (u) => `cp /etc/resolv.conf /tmp/resolv.v4; echo nameserver ${gw6(u)} > /etc/resolv.conf; nslookup api.github.com; echo NS6SYN_RC=$?; echo ${E(3)}\r`],
    [DONE(3), null],
  ],
  nat64: [
    ['SBCNET_READY', `cat /tmp/lease; cat /proc/net/if_inet6; echo ${E(1)}\r`],
    [DONE(1), leaseDump],
    [DONE(2), `ping6 -c 2 -W 3 64:ff9b::101:101; echo P6NAT_RC=$?; echo ${E(3)}\r`],
    [DONE(3), (u) => `cp /etc/resolv.conf /tmp/resolv.v4; echo nameserver ${gw6(u)} > /etc/resolv.conf; nslookup api.github.com; echo NS6_RC=$?; echo ${E(4)}\r`],
    [DONE(4), String.raw`printf '%b' 'GET / HTTP/1.0\015\012Host: api.github.com\015\012User-Agent: pi3v6-cell\015\012Connection: close\015\012\015\012' > /tmp/req; { cat /tmp/req; sleep 5; } | /usr/bin/openssl s_client -connect '[64:ff9b::14cf:4955]:443' -servername api.github.com -verify_return_error > /tmp/nat64body 2>/tmp/nat64err; echo NAT64TCP_RC=$?; grep -E 'Verify return code' /tmp/nat64body /tmp/nat64err; grep -m1 'HTTP/1' /tmp/nat64body; wc -c /tmp/nat64body; echo ` + E(5) + '\r'],
    [DONE(5), null],
  ],
  https: [
    ['SBCNET_READY', `cat /tmp/lease; cat /etc/resolv.conf; cat /proc/net/if_inet6; echo ${E(1)}\r`],
    [DONE(1), 'sleep 3; ' + String.raw`printf '%b' 'GET / HTTP/1.0\015\012Host: example.com\015\012Connection: close\015\012\015\012' > /tmp/req; { cat /tmp/req; sleep 5; } | /usr/bin/openssl s_client -connect example.com:443 -servername example.com -verify_return_error > /tmp/body 2>/tmp/err; echo HTTPS_RC=$?; grep -E 'Verify return code' /tmp/body /tmp/err; grep -m1 'HTTP/1' /tmp/body; wc -c /tmp/body; echo ` + E(2) + '\r'],
    [DONE(2), (u) => `cp /etc/resolv.conf /tmp/resolv.v4; echo nameserver ${gw6(u)} > /etc/resolv.conf; nslookup api.github.com; echo NS6_RC=$?; ` + String.raw`printf '%b' 'GET / HTTP/1.0\015\012Host: api.github.com\015\012User-Agent: pi3v6-cell\015\012Connection: close\015\012\015\012' > /tmp/req6; { cat /tmp/req6; sleep 5; } | /usr/bin/openssl s_client -connect api.github.com:443 -servername api.github.com -verify_return_error > /tmp/body6 2>/tmp/err6; echo HTTPS6_RC=$?; grep -E 'Verify return code' /tmp/body6 /tmp/err6; grep -m1 'HTTP/1' /tmp/body6; wc -c /tmp/body6; echo ` + E(3) + '\r'],
    [DONE(3), null],
  ],
};
const steps = stepsByScenario[scenario];
if (!steps) throw new Error(`SBC_SCENARIO must be one of ${Object.keys(stepsByScenario).join('|')}`);

const t0 = performance.now(), wall = () => (performance.now() - t0) * 1e6;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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
    const out = typeof send === 'function' ? send(uart.slice(0, at + want.length)) : send;
    if (out) pending.push(...Buffer.from(out));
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
const rc = (name) => { const m = uart.match(new RegExp(`${name}=(\\d+)`)); return m ? Number(m[1]) : null; };
const lease = uart.match(/LEASE ip=(192\.168\.4\.\d+)/)?.[1] ?? uart.match(/inet (192\.168\.4\.\d+)\//)?.[1] ?? null;
const ula = uart.match(/fd00:[0-9a-f:]+\/64/)?.[0] ?? uart.match(/^fd00[0-9a-f]{28} /m)?.[0] ?? null;
const synth = uart.match(/64:ff9b::[0-9a-f:]+/)?.[0] ?? null;
const verifyOk = /Verify return code: 0/.test(uart);
const httpOk = /HTTP\/1\.1 200 OK/.test(uart);
let pass = step === steps.length && !stopped;
if (scenario === 'slaac') pass &&= rc('P6LL_RC') === 0 && rc('P6ULA_RC') === 0 && !!ula;
if (scenario === 'dns64') pass &&= rc('NS6SYN_RC') === 0 && !!synth;
if (scenario === 'nat64') pass &&= rc('P6NAT_RC') === 0 && rc('NS6_RC') === 0 && rc('NAT64TCP_RC') === 0 && verifyOk && httpOk;
if (scenario === 'https') pass &&= rc('HTTPS_RC') === 0 && rc('HTTPS6_RC') === 0 && verifyOk && httpOk;
if (gwUrl && scenario !== 'diag') pass &&= netStats.sent > 0 && netStats.received > 0;
const hwm = fs.readFileSync('/proc/self/status', 'utf8').match(/^VmHWM:\s+(\d+) kB/m)?.[1];
console.log(`\n--- ${pass ? 'PASS' : 'INCOMPLETE'}: pi3v6 ${modelName} ${scenario}${gwUrl ? ' gateway' : ''}, wall ${el.toFixed(1)} s, ${(ex.sbc_insns() / 1e9).toFixed(2)} G insns (${(ex.sbc_insns() / el / 1e6).toFixed(0)} MIPS), ${ex.sbc_jit_blocks()} blocks compiled, guest ${(ex.sbc_now_ns() / 1e9).toFixed(2)} s, node VmHWM ${hwm ? `${(hwm / 1024).toFixed(0)} MiB (${hwm} KiB)` : 'n/a'}`);
for (const m of marks) console.log('  ' + m);
console.log(`  lease ${lease ?? 'none'}, ula ${ula ?? 'none'}, synth ${synth ?? 'none'}, RCs P6LL=${rc('P6LL_RC')} P6ULA=${rc('P6ULA_RC')} NS6SYN=${rc('NS6SYN_RC')} P6NAT=${rc('P6NAT_RC')} NAT64TCP=${rc('NAT64TCP_RC')} HTTPS=${rc('HTTPS_RC')} HTTPS6=${rc('HTTPS6_RC')}, verify0=${verifyOk}, http200=${httpOk}`);
if (gwUrl) console.log(`  gateway frames sent ${netStats.sent}, received ${netStats.received}`);
if (netSock) { try { netSock.close(); } catch { /* already closed */ } }
process.exit(pass ? 0 : 1);
