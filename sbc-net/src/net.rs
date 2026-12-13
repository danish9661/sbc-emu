//! A minimal virtual network behind the virtual access point: DHCP, ARP and ICMP echo, enough for
//! firmware to get an IP address and see the link as usable. Frames in and out are Ethernet II.
//!
//! Default layout (QEMU's user-mode numbering, so it looks familiar):
//!   10.0.2.2  gateway / DHCP server  (MAC 02:53:49:4d:00:02)
//!   10.0.2.3  DNS
//!   10.0.2.15 the station
//! Outbound traffic to the real world needs a NAT backend (docs/networking-plan.md); until then this
//! answers everything on the local subnet.

pub(crate) mod packet;
use packet::{checksum, ethernet, ip_packet, transport_checksum, udp_packet, GATEWAY_MAC};

pub struct VirtualNet {
    pub gw_mac: [u8; 6],
    pub gw_ip: [u8; 4],
    pub dns_ip: [u8; 4],
    pub sta_ip: [u8; 4],
    pub mask: [u8; 4],
    pub log: bool,
    /// External uplink (the browser gateway bridge): when set, everything this
    /// network does not answer itself (DHCP/ARP/DNS/NTP below) is queued raw
    /// instead of being refused locally, and raw frames via
    /// [`external_in`](Self::external_in) are delivered to the station.
    /// `None` is the stock isolated network. The queue is host-side only state.
    pub external: bool,
    /// Pure L2 bridge to the OpenHW gateway: when set, this network answers
    /// nothing itself — DHCP, ARP, DNS and every other frame leave raw for
    /// the gateway room (192.168.4.0/24), which leases the address, serves
    /// DNS and NATs to the host network. Implies `external` for egress.
    /// `external` without `bridge` keeps the older behaviour (local
    /// DHCP/DNS/NTP on 10.0.2.0/24, only nonlocal traffic leaves raw).
    /// Host-side state only, like `external` (skipped by snapshots).
    pub bridge: bool,
    /// Raw Ethernet frames waiting to leave through the external uplink.
    pub egress: std::collections::VecDeque<Vec<u8>>,
    /// Frames received from the external uplink, delivered by `poll`.
    ingress: std::collections::VecDeque<Vec<u8>>,
    /// user-mode NAT to the host's network; None keeps everything inside the emulated subnet
    pub nat: Option<crate::nat::Nat>,
    pub dhcp_acks: u64,
    pub dns_answers: u64,
    pub ntp_answers: u64,
    pub tcp_rejects: u64,
    pub arp_replies: u64,
    pub pings: u64,
    pub unhandled: u64,
    now_us: u64,
    /// the station's MAC, learned from its frames (forwarded connections go there)
    guest_mac: Option<[u8; 6]>,
    last_arp_us: u64,
}

fn be16(b: &[u8]) -> u16 { u16::from_be_bytes([b[0], b[1]]) }
fn be32(b: &[u8]) -> u32 { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }

fn mac_str(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":") }
fn ip4_str(b: &[u8]) -> String { format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]) }
fn ip6_str(b: &[u8]) -> String { std::net::Ipv6Addr::from(<[u8; 16]>::try_from(b).unwrap()).to_string() }

/// One-line frame decode for `SBC_NET_LOG` tracing (`VirtualNet::log`): enough to
/// tell, per frame, direction-relevant protocol/ports/flags/sizes without a dump.
/// Extension headers are not walked (the first next-header byte is reported).
pub fn describe_frame(eth: &[u8]) -> String {
    if eth.len() < 14 { return format!("short({}B)", eth.len()); }
    let et = be16(&eth[12..14]);
    let mut s = format!("{}->{} {:#06x} {}B", mac_str(&eth[6..12]), mac_str(&eth[0..6]), et, eth.len());
    let l4 = |proto: u8, body: &[u8], s: &mut String| match proto {
        6 if body.len() >= 20 => {
            let hl = (body[12] >> 4) as usize * 4;
            let mut fl = String::new();
            for (bit, name) in [(0x01, "FIN"), (0x02, "SYN"), (0x04, "RST"), (0x08, "PSH"), (0x10, "ACK"), (0x20, "URG"), (0x40, "ECE"), (0x80, "CWR")] {
                if body[13] & bit != 0 { if !fl.is_empty() { fl.push('+'); } fl.push_str(name); }
            }
            s.push_str(&format!(" TCP {}->{} seq={} ack={} [{}] hdr={} pay={} win={} csum={:#06x}",
                be16(&body[0..2]), be16(&body[2..4]), be32(&body[4..8]), be32(&body[8..12]), fl, hl, body.len().saturating_sub(hl), be16(&body[14..16]), be16(&body[16..18])));
        }
        17 if body.len() >= 8 => s.push_str(&format!(" UDP {}->{} len={} pay={}", be16(&body[0..2]), be16(&body[2..4]), be16(&body[4..6]), be16(&body[4..6]).saturating_sub(8))),
        1 if body.len() >= 2 => s.push_str(&format!(" ICMP type={} code={}", body[0], body[1])),
        58 if body.len() >= 2 => s.push_str(&format!(" ICMPv6 type={} code={}", body[0], body[1])),
        _ => s.push_str(&format!(" proto={} {}B", proto, body.len())),
    };
    match et {
        0x0806 if eth.len() >= 42 => {
            let op = be16(&eth[20..22]);
            s.push_str(&format!(" ARP {} {} -> {}", if op == 1 { "who-has" } else { "reply" }, ip4_str(&eth[28..32]), ip4_str(&eth[38..42])));
        }
        0x0800 if eth.len() >= 34 => {
            let ihl = (eth[14] & 0xf) as usize * 4;
            let total = be16(&eth[16..18]) as usize;
            let proto = eth[23];
            s.push_str(&format!(" {}->{} proto={} ihl={} total={}", ip4_str(&eth[26..30]), ip4_str(&eth[30..34]), proto, ihl, total));
            if ihl >= 20 && 14 + ihl <= eth.len() {
                let end = total.min(eth.len() - 14).max(ihl);
                l4(proto, &eth[14 + ihl..14 + end], &mut s);
            }
        }
        0x86dd if eth.len() >= 54 => {
            let plen = be16(&eth[18..20]) as usize;
            let next = eth[20];
            s.push_str(&format!(" {}->{} next={} plen={}", ip6_str(&eth[22..38]), ip6_str(&eth[38..54]), next, plen));
            let end = plen.min(eth.len() - 54);
            l4(next, &eth[54..54 + end], &mut s);
        }
        _ => {}
    }
    s
}
fn ntp_fraction(nanos: u32) -> u32 {
    (((nanos as u64) << 32) / 1_000_000_000) as u32
}

impl VirtualNet {
    pub fn new(log: bool) -> Self {
        VirtualNet { gw_mac: GATEWAY_MAC, gw_ip: [10, 0, 2, 2], dns_ip: [10, 0, 2, 3],
                     sta_ip: [10, 0, 2, 15], mask: [255, 255, 255, 0],
                     log, external: false, bridge: false, egress: std::collections::VecDeque::new(), ingress: std::collections::VecDeque::new(),
                     nat: None, dhcp_acks: 0, dns_answers: 0, ntp_answers: 0, tcp_rejects: 0, arp_replies: 0, pings: 0, unhandled: 0, now_us: 0, guest_mac: None, last_arp_us: 0 }
    }

    /// Queue one raw Ethernet frame for the external uplink (bounded, like the
    /// NIC queues: once full, new frames are dropped, not the queued ones).
    fn push_egress(&mut self, eth: &[u8]) {
        // Frame-size cap: a guest NIC frame is at most a jumbo frame here;
        // anything larger is a modelling error, not traffic to forward.
        if eth.len() <= 4096 && self.egress.len() < 512 { self.egress.push_back(eth.to_vec()); }
    }

    /// Hand a raw Ethernet frame from the external uplink (e.g. the gateway's
    /// WebSocket) to the station; `poll` delivers it. Only Ethernet II frames
    /// (ARP/IPv4/IPv6) are accepted; anything else is dropped.
    pub fn external_in(&mut self, eth: &[u8]) {
        if eth.len() < 14 || eth.len() > 4096 { return; }
        match be16(&eth[12..14]) { 0x0806 | 0x0800 | 0x86dd => {} _ => return }
        if self.log { eprintln!("[net] IN  {}", describe_frame(eth)); }
        if self.ingress.len() < 512 { self.ingress.push_back(eth.to_vec()); }
    }

    /// Handle one Ethernet frame from the station; returns frames to send back to it.
    pub fn handle(&mut self, eth: &[u8], now_us: u64) -> Vec<Vec<u8>> {
        if eth.len() < 14 { return Vec::new(); }
        self.now_us = now_us;
        let mut src = [0u8; 6]; src.copy_from_slice(&eth[6..12]);
        if src[0] & 1 == 0 { self.guest_mac = Some(src); }
        if self.log { eprintln!("[net] OUT {}", describe_frame(eth)); }
        // Pure bridge: the gateway owns DHCP/ARP/DNS/NAT, so every Ethernet
        // frame the guest sends leaves raw and nothing is answered here.
        if self.bridge {
            match be16(&eth[12..14]) { 0x0806 | 0x0800 | 0x86dd => self.push_egress(eth), _ => { self.unhandled += 1; } }
            return Vec::new();
        }
        match be16(&eth[12..14]) {
            0x0806 => self.arp(&eth[14..], &src, eth),
            0x0800 => self.ipv4(&eth[14..], &src, eth),
            // IPv6 is never answered locally: on an external uplink it leaves raw.
            0x86dd if self.external => { self.push_egress(eth); Vec::new() }
            et => { self.unhandled += 1; if self.log { eprintln!("[net] ignoring ethertype {:#06x} ({} bytes)", et, eth.len()); } Vec::new() }
        }
    }

    fn frame(&self, dst: &[u8; 6], ethertype: u16, payload: &[u8]) -> Vec<u8> {
        ethernet(dst, &self.gw_mac, ethertype, payload)
    }

    fn arp(&mut self, p: &[u8], src: &[u8; 6], eth: &[u8]) -> Vec<Vec<u8>> {
        if p.len() < 28 || be16(&p[6..8]) != 1 { return Vec::new(); }          // only requests
        let target = &p[24..28];
        if target == self.sta_ip { return Vec::new(); }                          // not ours to answer
        // External uplink: a request for the gateway itself is still answered
        // here (the gateway's MAC is the one the guest route uses); a request
        // for a peer on this subnet belongs to the room the uplink joins.
        if self.external && target != &self.gw_ip {
            let mut t = [0u8; 4]; t.copy_from_slice(target);
            if (t[0] == self.gw_ip[0] && t[1] == self.gw_ip[1] && t[2] == self.gw_ip[2]) || t == [255u8; 4] {
                self.push_egress(eth); return Vec::new();
            }
        }
        let mut r = Vec::with_capacity(28);
        r.extend_from_slice(&[0, 1, 8, 0, 6, 4, 0, 2]);                          // ethernet/ipv4, reply
        r.extend_from_slice(&self.gw_mac); r.extend_from_slice(target);           // sender = the address asked for
        r.extend_from_slice(src); r.extend_from_slice(&p[14..18]);                // target = the station
        self.arp_replies += 1;
        if self.log { eprintln!("[net] ARP who-has {}.{}.{}.{} -> {}", target[0], target[1], target[2], target[3], crate::wifi::mac_str(&self.gw_mac)); }
        vec![self.frame(src, 0x0806, &r)]
    }

    fn invalid_ipv4(&mut self) -> Vec<Vec<u8>> {
        self.unhandled += 1;
        if self.log { eprintln!("[net] ignoring malformed or fragmented IPv4 packet"); }
        Vec::new()
    }

    fn ipv4(&mut self, p: &[u8], src: &[u8; 6], eth: &[u8]) -> Vec<Vec<u8>> {
        if p.len() < 20 { return self.invalid_ipv4(); }
        let ihl = ((p[0] & 0xf) as usize) * 4;
        if p[0] >> 4 != 4 || ihl < 20 || p.len() < ihl { return self.invalid_ipv4(); }
        // Trust the header's total length: the frame may carry padding or a trailing FCS.
        let total = u16::from_be_bytes([p[2], p[3]]) as usize;
        if total < ihl || total > p.len() || be16(&p[6..8]) & 0x3fff != 0 { return self.invalid_ipv4(); }
        let (proto, mut body) = (p[9], &p[ihl..total]);
        // External uplink (no socket NAT on this host, e.g. the browser): a
        // packet that is not for this network's own services or the station
        // leaves raw; the host side (the gateway) NATs it. With the socket
        // NAT attached the packets go through it as before, never as raw
        // frames, so the two backends cannot double-forward a packet.
        if self.external && self.nat.is_none() {
            let mut sip0 = [0u8; 4]; sip0.copy_from_slice(&p[12..16]);
            let mut dip0 = [0u8; 4]; dip0.copy_from_slice(&p[16..20]);
            let _ = sip0;
            let is_dhcp = proto == 17 && body.len() >= 8 && be16(&body[2..4]) == 67;
            let is_dns = proto == 17 && body.len() >= 8 && be16(&body[2..4]) == 53 && dip0 == self.dns_ip;
            let is_ntp = proto == 17 && body.len() >= 8 && be16(&body[2..4]) == 123 && dip0 == self.dns_ip;
            let local = dip0 == self.gw_ip || dip0 == self.dns_ip || dip0 == [255u8; 4] || dip0 == self.sta_ip;
            if !local && !is_dhcp && !is_dns && !is_ntp {
                self.push_egress(eth);
                return Vec::new();
            }
        }
        if proto == 17 {
            if body.len() < 8 { return self.invalid_ipv4(); }
            let len = be16(&body[4..6]) as usize;
            if len < 8 || len > body.len() { return self.invalid_ipv4(); }
            body = &body[..len];
        }
        let mut sip = [0u8; 4]; sip.copy_from_slice(&p[12..16]);
        let mut dip = [0u8; 4]; dip.copy_from_slice(&p[16..20]);
        match proto {
            17 if body.len() >= 8 && be16(&body[2..4]) == 67 => self.dhcp(&body[8..], src),
            // with NAT the flow goes out through a host socket; DNS is redirected to the host's own
            // resolver but still looks like it came from the emulated one
            17 if body.len() >= 8 && self.nat.is_some() => {
                let (sport, dport) = (be16(&body[0..2]), be16(&body[2..4]));
                let (host_dst, reply_src) = if dport == 53 { (self.nat.as_ref().unwrap().resolver, dip) } else { (dip, dip) };
                let now = self.now_us;
                self.nat.as_mut().unwrap().udp_out(src, &sip, sport, &host_dst, &reply_src, dport, &body[8..], now);
                Vec::new()
            }
            6 if self.nat.is_some() => {
                let now = self.now_us;
                self.nat.as_mut().unwrap().tcp_in(src, &sip, &dip, body, now)
            }
            17 if body.len() >= 8 && be16(&body[2..4]) == 53 => self.dns(&body[8..], src, &sip, &dip, be16(&body[0..2])),
            17 if body.len() >= 8 && be16(&body[2..4]) == 123 => self.ntp(&body[8..], src, &sip, &dip, be16(&body[0..2])),
            // On an external uplink a SYN leaves raw (the host side answers
            // it); only the isolated network refuses connections itself.
            6 if !self.external && body.len() >= 20 && body[13] & 0x02 != 0 && body[13] & 0x10 == 0 => self.tcp_reject(body, src, &sip, &dip),
            1 if body.len() >= 8 && body[0] == 8 => {                              // ICMP echo request
                let mut icmp = body.to_vec(); icmp[0] = 0; icmp[2] = 0; icmp[3] = 0;
                let c = checksum(&icmp, 0).to_be_bytes(); icmp[2] = c[0]; icmp[3] = c[1];
                self.pings += 1;
                let mut dst_ip = [0u8; 4]; dst_ip.copy_from_slice(&p[12..16]);
                let mut src_ip = [0u8; 4]; src_ip.copy_from_slice(&p[16..20]);
                if self.log { eprintln!("[net] ICMP echo request -> reply ({} bytes)", icmp.len()); }
                vec![self.frame(src, 0x0800, &ip_packet(1, &src_ip, &dst_ip, &icmp))]
            }
            _ => { self.unhandled += 1; if self.log { eprintln!("[net] ignoring IPv4 proto {} ({} bytes)", proto, p.len()); } Vec::new() }
        }
    }

    /// BOOTP/DHCP: answer DISCOVER with OFFER and REQUEST with ACK.
    fn dhcp(&mut self, d: &[u8], src: &[u8; 6]) -> Vec<Vec<u8>> {
        if d.len() < 240 || d[0] != 1 || d[236..240] != [0x63, 0x82, 0x53, 0x63] { return Vec::new(); }
        let mut msg_type = 0u8;
        let mut i = 240;
        while i + 1 < d.len() {
            let (opt, len) = (d[i], d[i + 1] as usize);
            if opt == 255 { break; }
            if opt == 0 { i += 1; continue; }
            if i + 2 + len > d.len() { break; }
            if opt == 53 && len == 1 { msg_type = d[i + 2]; }
            i += 2 + len;
        }
        let reply_type = match msg_type { 1 => 2, 3 => 5, _ => return Vec::new() };   // DISCOVER->OFFER, REQUEST->ACK

        let mut b = vec![0u8; 240];
        b[0] = 2; b[1] = 1; b[2] = 6;                                   // BOOTREPLY, ethernet, 6-byte MAC
        b[4..8].copy_from_slice(&d[4..8]);                              // xid
        b[10..12].copy_from_slice(&d[10..12]);                          // flags
        b[16..20].copy_from_slice(&self.sta_ip);                        // yiaddr
        b[20..24].copy_from_slice(&self.gw_ip);                         // siaddr
        b[28..34].copy_from_slice(src);                                 // chaddr
        b[236..240].copy_from_slice(&[0x63, 0x82, 0x53, 0x63]);
        b.extend_from_slice(&[53, 1, reply_type]);
        b.extend_from_slice(&[54, 4]); b.extend_from_slice(&self.gw_ip);         // server id
        b.extend_from_slice(&[51, 4, 0, 1, 0x51, 0x80]);                          // lease 86400 s
        b.extend_from_slice(&[1, 4]); b.extend_from_slice(&self.mask);
        b.extend_from_slice(&[3, 4]); b.extend_from_slice(&self.gw_ip);           // router
        b.extend_from_slice(&[6, 4]); b.extend_from_slice(&self.dns_ip);          // DNS
        b.push(255);
        while b.len() < 300 { b.push(0); }

        let mut udp = Vec::with_capacity(8 + b.len());
        udp.extend_from_slice(&67u16.to_be_bytes()); udp.extend_from_slice(&68u16.to_be_bytes());
        udp.extend_from_slice(&((8 + b.len()) as u16).to_be_bytes()); udp.extend_from_slice(&[0, 0]);   // checksum optional in IPv4
        udp.extend_from_slice(&b);

        if reply_type == 5 { self.dhcp_acks += 1; }
        if self.log { eprintln!("[net] DHCP {} -> {} for {}.{}.{}.{}", if msg_type == 1 { "DISCOVER" } else { "REQUEST" },
                                if reply_type == 2 { "OFFER" } else { "ACK" },
                                self.sta_ip[0], self.sta_ip[1], self.sta_ip[2], self.sta_ip[3]); }
        // Unicast the reply unless the client asked for a broadcast one (BOOTP flags bit 15): a
        // unicast frame travels under the pairwise key, which keeps the group key out of the picture.
        let want_bcast = d[10] & 0x80 != 0;
        let (l2, l3) = if want_bcast { ([0xffu8; 6], [255u8, 255, 255, 255]) } else { (*src, self.sta_ip) };
        let ip = ip_packet(17, &self.gw_ip, &l3, &udp);
        vec![self.frame(&l2, 0x0800, &ip)]
    }
}

impl VirtualNet {
    /// Pump the NAT's host sockets; returns frames for the guest.
    pub fn poll(&mut self, now_us: u64) -> Vec<Vec<u8>> {
        self.now_us = now_us;
        let guest = self.guest_mac.map(|m| (m, self.sta_ip));
        let mut out = match &mut self.nat { Some(n) => n.poll(now_us, guest, self.gw_ip), None => Vec::new() };
        // Frames that arrived from the external uplink go to the station now.
        out.extend(self.ingress.drain(..));
        // forwarded connections need the station's MAC: ask for it (once a second) until it talks
        if guest.is_none() && self.nat.as_ref().is_some_and(|n| n.has_forwards()) && now_us.wrapping_sub(self.last_arp_us) >= 1_000_000 {
            self.last_arp_us = now_us;
            let mut r = Vec::with_capacity(28);
            r.extend_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]);                       // ethernet/ipv4, request
            r.extend_from_slice(&self.gw_mac); r.extend_from_slice(&self.gw_ip);
            r.extend_from_slice(&[0; 6]); r.extend_from_slice(&self.sta_ip);
            out.push(self.frame(&[0xff; 6], 0x0806, &r));
        }
        out
    }

    /// Answer A queries with the local resolver address, so name lookups resolve to something that
    /// exists in the emulated network (NTP in particular). AAAA is answered empty so IPv6 is skipped.
    fn dns(&mut self, q: &[u8], src: &[u8; 6], sip: &[u8; 4], dip: &[u8; 4], sport: u16) -> Vec<Vec<u8>> {
        if q.len() < 12 || be16(&q[2..4]) & 0x8000 != 0 { return Vec::new(); }
        let mut i = 12;
        let mut name = String::new();
        while i < q.len() && q[i] != 0 {
            let l = q[i] as usize;
            if l > 63 || i + 1 + l > q.len() { return Vec::new(); }
            if !name.is_empty() { name.push('.'); }
            name.push_str(&String::from_utf8_lossy(&q[i + 1..i + 1 + l]));
            i += 1 + l;
        }
        if i + 5 > q.len() { return Vec::new(); }
        let qtype = be16(&q[i + 1..i + 3]);
        let qend = i + 5;
        let mut r = Vec::with_capacity(qend + 16);
        r.extend_from_slice(&q[0..2]);                                  // transaction id
        r.extend_from_slice(&[0x81, 0x80, 0, 1]);                        // response, recursion available
        r.extend_from_slice(&(if qtype == 1 { 1u16 } else { 0 }).to_be_bytes());   // answer count
        r.extend_from_slice(&[0, 0, 0, 0]);
        r.extend_from_slice(&q[12..qend]);
        if qtype == 1 {
            r.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);      // A, TTL 60
            r.extend_from_slice(&self.dns_ip);
        }
        self.dns_answers += 1;
        if self.log { eprintln!("[net] DNS {} {} -> {}", name, if qtype == 1 { "A" } else { "AAAA" },
                                if qtype == 1 { format!("{}.{}.{}.{}", self.dns_ip[0], self.dns_ip[1], self.dns_ip[2], self.dns_ip[3]) } else { "(none)".into() }); }
        let udp = udp_packet(dip, sip, 53, sport, &r);
        vec![self.frame(src, 0x0800, &ip_packet(17, dip, sip, &udp))]
    }

    /// SNTP: hand out the host's clock, so firmware waiting for time gets it.
    #[allow(clippy::identity_op, reason = "the zero leap-indicator field remains visible in the packed header")]
    fn ntp(&mut self, q: &[u8], src: &[u8; 6], sip: &[u8; 4], dip: &[u8; 4], sport: u16) -> Vec<Vec<u8>> {
        if q.len() < 48 { return Vec::new(); }
        let now = std::time::Duration::from_millis(crate::host::unix_time_ms());
        let secs = (now.as_secs() + 2_208_988_800) as u32;               // seconds since 1900
        let frac = ntp_fraction(now.subsec_nanos());
        let mut r = vec![0u8; 48];
        r[0] = (0 << 6) | (4 << 3) | 4;                                  // no warning, version 4, server
        r[1] = 1;                                                        // stratum 1
        r[2] = q[2]; r[3] = 0xec;                                        // poll, precision
        r[12..16].copy_from_slice(b"LOCL");
        for off in [16usize, 32, 40] {                                   // reference, receive, transmit
            r[off..off + 4].copy_from_slice(&secs.to_be_bytes());
            r[off + 4..off + 8].copy_from_slice(&frac.to_be_bytes());
        }
        r[24..32].copy_from_slice(&q[40..48]);                           // originate = client transmit
        self.ntp_answers += 1;
        if self.log { eprintln!("[net] NTP request -> host time ({} s since 1900)", secs); }
        let udp = udp_packet(dip, sip, 123, sport, &r);
        vec![self.frame(src, 0x0800, &ip_packet(17, dip, sip, &udp))]
    }

    /// Nothing here speaks TCP yet, so refuse connections immediately instead of letting firmware
    /// sit in a 30-second connect timeout. A NAT backend is what will make these work.
    fn tcp_reject(&mut self, t: &[u8], src: &[u8; 6], sip: &[u8; 4], dip: &[u8; 4]) -> Vec<Vec<u8>> {
        let (sport, dport) = (be16(&t[0..2]), be16(&t[2..4]));
        let seq = u32::from_be_bytes([t[4], t[5], t[6], t[7]]);
        let mut r = Vec::with_capacity(20);
        r.extend_from_slice(&dport.to_be_bytes()); r.extend_from_slice(&sport.to_be_bytes());
        r.extend_from_slice(&[0, 0, 0, 0]);                              // seq 0
        r.extend_from_slice(&seq.wrapping_add(1).to_be_bytes());          // ack the SYN
        r.extend_from_slice(&[0x50, 0x14, 0, 0, 0, 0, 0, 0]);            // RST|ACK
        let c = transport_checksum(dip, sip, 6, &r).to_be_bytes(); r[16] = c[0]; r[17] = c[1];
        self.tcp_rejects += 1;
        if self.log { eprintln!("[net] TCP {}.{}.{}.{}:{} -> refused (no NAT backend yet)", dip[0], dip[1], dip[2], dip[3], dport); }
        vec![self.frame(src, 0x0800, &ip_packet(6, dip, sip, &r))]
    }
}

// The host side of NAT (its sockets) is not part of a snapshot: a guest's connections through it
// end, as if the cable had been out.
// The external uplink's mode and queues are host-side state (like the NAT):
// a restored machine starts disconnected, as if the cable had been out.
emu_core::snap_struct!(VirtualNet { gw_mac, gw_ip, dns_ip, sta_ip, mask, dhcp_acks, dns_answers, ntp_answers, tcp_rejects, arp_replies, pings, unhandled, now_us, guest_mac, last_arp_us } skip { log, nat, external, bridge, egress, ingress });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntp_fraction_converts_nanoseconds() {
        assert_eq!(ntp_fraction(500_000_000), 0x8000_0000);
        assert_eq!(ntp_fraction(250_000_000), 0x4000_0000);
    }

    #[test]
    fn malformed_ip_udp_and_icmp_are_rejected_before_dispatch() {
        let mut net = VirtualNet::new(false);
        net.nat = Some(crate::nat::Nat::new(false));
        for proto in [1, 17] {
            for len in 0..8 {
                let mut body = vec![0; len];
                if proto == 1 && len > 0 { body[0] = 8; }
                let packet = ip_packet(proto, &net.sta_ip, &net.gw_ip, &body);
                assert!(net.ipv4(&packet, &[2; 6], &[]).is_empty());
            }
        }
        let mut packet = ip_packet(1, &net.sta_ip, &net.gw_ip, &[8; 8]);
        for ihl in 0..5 {
            packet[0] = 0x40 | ihl;
            assert!(net.ipv4(&packet, &[2; 6], &[]).is_empty());
        }
        packet[0] = 0x45;
        packet[6] = 0x20; // fragments are not reassembled by this relay
        assert!(net.ipv4(&packet, &[2; 6], &[]).is_empty());
        assert_eq!(net.pings, 0);
        assert_eq!(net.unhandled, 22);
    }

    #[test]
    fn ipv4_options_df_and_frame_padding_preserve_icmp_payload() {
        let mut net = VirtualNet::new(false);
        let request = [8, 0, 0, 0, 0x12, 0x34, 0, 1, 0x42];
        let mut packet = ip_packet(1, &net.sta_ip, &net.gw_ip, &request);
        packet.splice(20..20, [1, 1, 0, 0]); // Four bytes of IPv4 options.
        packet[0] = 0x46;
        packet[6] = 0x40; // DF does not require fragment reassembly.
        let total = packet.len() as u16;
        packet[2..4].copy_from_slice(&total.to_be_bytes());
        packet.extend_from_slice(&[0; 12]); // Link-layer trailer is outside total_len.
        let reply = net.ipv4(&packet, &[2; 6], &[]);
        assert_eq!(reply.len(), 1);
        assert_eq!(&reply[0][38..], &request[4..]);
        assert_eq!(net.unhandled, 0);
    }

    #[test]
    fn udp_length_excludes_extra_ip_body_bytes() {
        let mut net = VirtualNet::new(false);
        let mut request = [0; 48]; request[0] = 0x23;
        let mut udp = udp_packet(&net.sta_ip, &net.gw_ip, 1234, 123, &request);
        udp.extend_from_slice(b"padding");
        let packet = ip_packet(17, &net.sta_ip, &net.gw_ip, &udp);
        let reply = net.ipv4(&packet, &[2; 6], &[]);
        assert_eq!(reply.len(), 1);
        assert_eq!(reply[0].len(), 14 + 20 + 8 + 48);
        assert_eq!(net.ntp_answers, 1);
        assert_eq!(net.unhandled, 0);
    }

    #[test]
    fn icmp_reply_uses_shared_valid_packet_checksums() {
        let mut net = VirtualNet::new(false);
        let mut request = vec![8, 0, 0, 0, 0x12, 0x34, 0, 1, 0x42];
        let check = checksum(&request, 0);
        request[2..4].copy_from_slice(&check.to_be_bytes());
        let packet = ip_packet(1, &net.sta_ip, &net.gw_ip, &request);
        let reply = net.ipv4(&packet, &[2; 6], &[]);
        assert_eq!(reply.len(), 1);
        assert_eq!(reply[0][34], 0);
        assert_eq!(checksum(&reply[0][14..34], 0), 0);
        assert_eq!(checksum(&reply[0][34..], 0), 0);
    }
}

/// Bound pending Ethernet frames consistently across board adapters. New arrivals
/// are dropped when the queue is full, retaining packets already accepted.
pub fn enqueue_bounded(queue: &mut std::collections::VecDeque<Vec<u8>>, frames: impl IntoIterator<Item=Vec<u8>>) {
    for frame in frames { if queue.len()<512 {queue.push_back(frame);} }
}

#[cfg(test)]
mod external_tests {
    use super::*;
    use crate::net::packet::ethernet;

    fn eth(sip: [u8; 4], dip: [u8; 4], body: &[u8], proto: u8) -> Vec<u8> {
        ethernet(&[2; 6], &[1; 6], 0x0800, &ip_packet(proto, &sip, &dip, body))
    }

    #[test]
    fn external_uplink_egresses_nonlocal_and_delivers_ingress() {
        let mut net = VirtualNet::new(false);
        net.external = true;
        // TCP SYN to the outside leaves raw (never refused locally).
        let mut syn = vec![0; 20];
        syn[12] = 5 << 4; syn[13] = 0x02;
        let f = eth(net.sta_ip, [8, 8, 8, 8], &syn, 6);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 1);
        assert_eq!(net.egress[0], f);
        assert_eq!(net.tcp_rejects, 0);
        // UDP to a nonlocal resolver leaves raw too.
        let f = eth(net.sta_ip, [1, 1, 1, 1], &udp_packet(&net.sta_ip, &[1, 1, 1, 1], 53, 53, &[0; 12]), 17);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 2);
        // DNS to our own resolver is still answered locally (a well-formed
        // query: id, flags, one question).
        let mut q = vec![0u8; 12];
        q[0..2].copy_from_slice(&7u16.to_be_bytes());
        q[4..6].copy_from_slice(&1u16.to_be_bytes());
        q.extend_from_slice(&[3, b'w', b'w', b'w', 0, 0, 1, 0, 1]);
        let f = eth(net.sta_ip, net.dns_ip, &udp_packet(&net.sta_ip, &net.dns_ip, 1234, 53, &q), 17);
        assert_eq!(net.handle(&f, 0).len(), 1);
        assert_eq!(net.egress.len(), 2);
        // IPv6 leaves raw; a non-IP ethertype is still just unhandled.
        let v6 = ethernet(&[2; 6], &[1; 6], 0x86dd, &[0; 40]);
        assert!(net.handle(&v6, 0).is_empty());
        assert_eq!(net.egress.len(), 3);
        // Ingress from the uplink is delivered by poll, junk is dropped.
        let reply = eth([8, 8, 8, 8], net.sta_ip, &syn, 6);
        net.external_in(&reply);
        net.external_in(&[0; 8]);
        let out = net.poll(1_000);
        assert_eq!(out, vec![reply]);
        assert!(net.poll(2_000).is_empty());
    }

    #[test]
    fn bridge_mode_forwards_everything_raw_and_answers_nothing() {
        let mut net = VirtualNet::new(false);
        net.external = true;
        net.bridge = true;
        // DHCP DISCOVER (UDP dport 67) leaves raw instead of being answered
        // with the local 10.0.2.15 lease: the gateway owns DHCP.
        let mut dhcp = vec![0u8; 240];
        dhcp[0] = 1;
        dhcp[236..240].copy_from_slice(&[0x63, 0x82, 0x53, 0x63]);
        dhcp.extend_from_slice(&[53, 1, 1, 255]);
        let f = eth([0, 0, 0, 0], [255, 255, 255, 255], &udp_packet(&[0, 0, 0, 0], &[255, 255, 255, 255], 68, 67, &dhcp), 17);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 1);
        assert_eq!(net.egress[0], f);
        assert_eq!(net.dhcp_acks, 0);
        // DNS to the gateway's resolver (192.168.4.1) leaves raw too, as does
        // ARP for the gateway and a TCP SYN; local counters stay untouched.
        let mut q = vec![0u8; 12];
        q[4..6].copy_from_slice(&1u16.to_be_bytes());
        q.extend_from_slice(&[3, b'w', b'w', b'w', 0, 0, 1, 0, 1]);
        let gw = [192, 168, 4, 1];
        let f = eth([192, 168, 4, 2], gw, &udp_packet(&[192, 168, 4, 2], &gw, 1234, 53, &q), 17);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 2);
        assert_eq!(net.dns_answers, 0);
        let mut syn = vec![0; 20];
        syn[12] = 5 << 4; syn[13] = 0x02;
        let f = eth([192, 168, 4, 2], [93, 184, 216, 34], &syn, 6);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 3);
        assert_eq!(net.tcp_rejects, 0);
        // ARP leaves raw (gateway answers for 192.168.4.1 itself).
        let mut arp = vec![0u8; 28];
        arp[6..8].copy_from_slice(&1u16.to_be_bytes());
        arp[24..28].copy_from_slice(&gw);
        let f = ethernet(&[1; 6], &[2; 6], 0x0806, &arp);
        assert!(net.handle(&f, 0).is_empty());
        assert_eq!(net.egress.len(), 4);
        assert_eq!(net.arp_replies, 0);
        // Ingress still delivered by poll; oversized junk dropped at ingress.
        let reply = eth([93, 184, 216, 34], [192, 168, 4, 2], &syn, 6);
        net.external_in(&reply);
        net.external_in(&vec![0u8; 5000]);
        assert_eq!(net.poll(1_000), vec![reply]);
    }

    #[test]
    fn isolated_network_still_refuses_and_answers() {
        let mut net = VirtualNet::new(false);
        let mut syn = vec![0; 20];
        syn[12] = 5 << 4; syn[13] = 0x02;
        let f = eth(net.sta_ip, [8, 8, 8, 8], &syn, 6);
        assert_eq!(net.handle(&f, 0).len(), 1); // the RST reply
        assert_eq!(net.tcp_rejects, 1);
        assert!(net.egress.is_empty());
    }
}

#[cfg(test)]
mod describe_tests {
    use super::*;
    use crate::net::packet::ethernet;
    #[test]
    fn describe_decodes_ipv6_tcp() {
        // IPv6 TCP SYN frame: 14 + 40 + 20
        let mut tcp = vec![0u8; 20];
        tcp[0..2].copy_from_slice(&1234u16.to_be_bytes());
        tcp[2..4].copy_from_slice(&443u16.to_be_bytes());
        tcp[12] = 5 << 4; tcp[13] = 0x02;
        tcp[14..16].copy_from_slice(&64240u16.to_be_bytes());
        let mut ip6 = vec![0x60, 0, 0, 0];
        ip6.extend_from_slice(&20u16.to_be_bytes());
        ip6.extend_from_slice(&[6, 64]);
        ip6.extend_from_slice(&[0xfd, 0x00, 0x00, 0x10, 0, 0, 0, 0, 0x5b, 0xc0, 0xff, 0xfe, 0x00, 0x00, 0x03, 0x01]);
        ip6.extend_from_slice(&[0x00, 0x64, 0xff, 0x9b, 0, 0, 0, 0, 0, 0, 0, 0, 0x14, 0xcf, 0x49, 0x55]);
        ip6.extend_from_slice(&tcp);
        let f = ethernet(&[2; 6], &[1; 6], 0x86dd, &ip6);
        let d = describe_frame(&f);
        assert!(d.contains("1234->443"), "{d}");
        assert!(d.contains("[SYN]"), "{d}");
        assert!(d.contains("pay=0"), "{d}");
        assert!(d.contains("fd00:10:0:0:5bc0:fffe:0:301") || d.contains("fd00:10::5bc0:fffe:0:301"), "{d}");
    }
}

#[cfg(test)] mod queue_tests {
    #[test] fn pending_frames_are_bounded() {
        let mut q=std::collections::VecDeque::new();
        super::enqueue_bounded(&mut q,(0..1000).map(|_|vec![1;64]));
        assert_eq!(q.len(),512);
    }
}
