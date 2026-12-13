# Guest internet through the OpenHW unified gateway (`--net gateway`)

The emulated NICs can reach the real network through the
[openhw-unified-gateway](https://github.com/OpenHW-Studio/openhw-studio-gateway)
instead of the built-in user-mode NAT (`--net nat`) or staying isolated
(`--net local|none`). The gateway is the same L2 hub the ESP32/Pico/STM32
boards use: raw Ethernet frames over a WebSocket, per-session rooms,
DHCP leases on 192.168.4.0/24, DNS at the gateway address, and gVisor NAT
egress to the host network.

## Native CLI (Pi 4)

```
sbc-emu run --board pi4b --kernel Image --initrd initramfs.cpio \
  --net gateway[:ws://HOST:PORT/api/network-gateway] \
  [--gateway-url ws://127.0.0.1:5030/api/network-gateway] \
  [--mac 02:5b:c0:00:00:01] \
  ...
```

- `--net gateway` = `ws://127.0.0.1:5030/api/network-gateway` (or
  `$SBC_GW_URL`, or `--gateway-url`, or the `:ws://…` suffix). Only
  `ws://` is supported natively (localhost is the intended deployment).
- `--mac AA:BB:CC:DD:EE:FF` sets the guest Ethernet MAC in the generated
  device tree, so concurrent guests hold distinct gateway leases.
- Each run joins its own gateway room (`?sessionId=sbc-<pid>-<nonce>`).
  The gateway treats `sbc-` rooms as isolated (own VN + own DHCP pool —
  see the gateway README), so guests never share a broadcast domain.
- Gateway down or lost mid-run is never fatal: the emulator logs it,
  turns the bridge off, and the guest falls back to the stock isolated
  local network (10.0.2.15 leases, external traffic refused locally).
  An unreachable gateway at boot therefore cannot hang the emulator.

The bridge is a dependency-free WebSocket client in `cli/src/gateway_bridge.rs`
(std-only RFC 6455: masked binary frames, ping/pong, text control frames
such as `BOARD_IP:` are logged). Guest egress is pumped after every run
slice; queues are bounded (512 frames) and frames over 4096 bytes are
dropped on both sides (the gateway hub drops guest frames over 16384).

## How it works (`sbc-net` bridge mode)

`VirtualNet.bridge = true` (with `external = true`) makes the virtual
network answer **nothing itself** — no DHCP, ARP, DNS or TCP handling.
Every Ethernet frame (ARP/IPv4/IPv6) leaves raw for the gateway room and
gateway replies are delivered by `poll`. This is the opposite of
`--net nat` (host sockets in-process) and of the older external mode
(local 10.0.2.0/24 services, only nonlocal traffic leaves). Bridge state
is host-side only and is skipped by snapshots, like the NAT.

In the browser the same mode is selected with mode bit 2 of
`sbc_net_mode` on freshly built machines, or with `sbc_net_bridge(on)`
on the current machine (the frontend runner uses it after restoring the
rp4b snapshot). The page supplies the `sbc_net_frame` import: it sends
the packed guest frames (`u16 LE len + bytes` each) over its WebSocket
and returns the packed gateway replies **byte count** in the same buffer.

## Security / policy

- One session = one gateway room = one isolated VN and DHCP pool slot;
  no cross-session reachability (verified: peer pings time out with
  incomplete ARP entries, both directions).
- Egress is the gateway's existing policy: outbound TCP/UDP/ICMP through
  gVisor NAT to the host's network; DNS via the gateway resolver
  (192.168.4.1, falling back to 8.8.8.8 in the lease). No inbound port
  forwards are created for isolated `sbc-` rooms (no `PORT_FORWARD`).
- DHCP leases are released on disconnect (gateway logs the release);
  a reconnecting guest is leased afresh.
- Frame-size caps: 4096 bytes (sbc-net egress/ingress queues), 16384
  bytes (gateway hub), 512 queued frames per direction.

## IPv6 (per-session ULA, DNS64, NAT64)

Isolated `sbc-` rooms also get a per-session IPv6 realm at creation:
an `fd00:1x::/64` ULA prefix (stride per room: fd00:10::/64,
fd00:11::/64, …), gateway at `prefix::1` and link-local `fe80::1`.
The gateway answers Router Solicitations and multicasts RAs every
7 s with that prefix and an RDNSS option pointing at the room ULA
(the DNS64 resolver); Neighbor Solicitations and echo for the room
ULA/`fe80::1` are answered at the hub. DNS64 at the room ULA
synthesizes AAAA 64:ff9b::/96 records from A answers, and the
existing userspace NAT64 engine translates TCP/UDP/ICMPv6 echo to
WKP destinations out to the host IPv4 network. The prefix is
released with the room on disconnect. Non-sbc rooms keep the ESP32
(fd00::/64) and Pico (fd00:4::/64) realms unchanged — sbc- rooms
skip the ESP32 unicast-RA path entirely.

The stock Pi firmware kernel has `CONFIG_IPV6=m` and the initramfs
ships no modules, so AF_INET6 is absent in the demo guest. The
shipped gateway guest is therefore built by
`scripts/pi4-gateway-fixture.sh`: raspberrypi/linux `bcm2711_defconfig`
plus IPv6 (and the BME280 IIO chain) built in, initramfs with BusyBox,
an OpenSSL 3.3.7 TLS client + CA bundle (`httpsget`, validation on —
BusyBox's internal wget TLS fails against ECDSA-only chains, and its
`ssl_client` applet is an fd-helper, not a standalone client), and an
init that brings eth0 up, forces `accept_ra=1`, DHCPs and sets the
clock with a tiny bundled SNTP client (`scripts/pi4-gateway-sntp.c` →
`/bin/sntpdate`; the guest clock otherwise starts at the epoch and TLS
validation fails on dates). `scripts/pi4-gateway-net.txt`
is the matching guest oracle (DHCPv4, SLAAC, ping6, DNS64 AAAA,
NAT64-translated HTTP, validated HTTPS).

## Proof sketch (native, Pi 4 + BusyBox guest, gateway on :5109)

DHCP lease 192.168.4.x from the gateway; `nslookup example.com` answered
by 192.168.4.1 with real addresses; `wget http://example.com/` → 200,
577 bytes; HTTPS via OpenSSL `s_client` → verify code 0, HTTP 200;
`ping 1.1.1.1` → replies through NAT; two concurrent guests with
distinct leases, each reaching the internet, neither able to ping the
other; lease release logged on exit; gateway killed mid-run → guest
fails fast and stays alive. The frontend lane
(`tests/e2e/sbc-gateway.spec.js`, rp4b in the browser) proves the same
path in Chromium.
