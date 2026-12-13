#!/bin/sh
# Pi 4 guest for `--net gateway` (docs/gateway-bridge.md): a kernel with
# IPv6 built in (the stock firmware kernel has CONFIG_IPV6=m and the
# initramfs ships no modules, so AF_INET6 is absent), plus an initramfs
# carrying BusyBox, a DHCP script, a CA bundle and OpenSSL 3.3.7 — the
# shipped TLS client path (`httpsget`, certificate validation ON; the
# stock BusyBox-internal TLS in wget fails against ECDSA-only chains).
#
#   scripts/pi4-gateway-fixture.sh [OUTDIR]     (default cache/pi4-gateway)
#
# Outputs: $OUTDIR/Image, $OUTDIR/initramfs-gateway.cpio. Re-running is
# cheap: downloads are checksum-verified and reused, the kernel build is
# skipped when $OUTDIR/Image exists (override with PI4_GW_REBUILD_KERNEL=1
# or PI4_GW_KERNEL_IMAGE=/path/to/Image to reuse a kernel build).
#
# Kernel: raspberrypi/linux rpi-6.18.y @ 7b0090ac2e6ef164e94320a1a8e1617f542510f7,
# bcm2711_defconfig + IPV6/BMP280/I2C built in (see the config delta below).
# Needs an aarch64 cross compiler on PATH (default prefix
# aarch64-none-linux-gnu-, override CROSS_COMPILE), e.g. ARM's
# aarch64-none-linux-gnu toolchain release, plus git, cpio and python3.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:-$ROOT/cache/pi4-gateway}
mkdir -p "$OUT"
cd "$ROOT"

fetch() { # URL FILE SHA256
  if ! { [ -f "$2" ] && echo "$3  $2" | sha256sum -c --status; }; then
    echo "fetching $2" >&2
    curl -fL --retry 3 -o "$2.part" "$1"
    mv "$2.part" "$2"
  fi
  echo "$3  $2" | sha256sum -c --status || { echo "$2: checksum mismatch" >&2; exit 1; }
}
fetch_in() { # DIR URL SHA256  (file name from URL)
  fetch "$2" "$1/$(basename "$2")" "$3"
}

APK_BASE=https://dl-cdn.alpinelinux.org/alpine/v3.20/main/aarch64
PKGS="$OUT/pkgs"
mkdir -p "$PKGS"
fetch_in "$PKGS" "$APK_BASE/busybox-static-1.36.1-r31.apk" 1d8e7a7fc2ed69bdb8eb7be9d962489c21a0f75b72d8a325437c8a09d4cfac70
fetch_in "$PKGS" "$APK_BASE/openssl-3.3.7-r0.apk"           25a282c33db50be3bc3e403d2eda19fb34eaff8cad8308b00b3ccf6389cfc72e
fetch_in "$PKGS" "$APK_BASE/libssl3-3.3.7-r0.apk"           7074e5b8fa4560e4bfd1566da365f2cf33c76be91eeeaf27d95a99fe00552164
fetch_in "$PKGS" "$APK_BASE/libcrypto3-3.3.7-r0.apk"        2831d5455f72447b266be24800b51dbadcbadf6628611cbb0e7c81f467552967
fetch_in "$PKGS" "$APK_BASE/musl-1.2.5-r4.apk"              71d53cd568d014bf71fa3f76819ddcd68d4f2ec5d9e9203e8ad4dd44667b9e9f
fetch_in "$PKGS" "$APK_BASE/ca-certificates-bundle-20261020-r0.apk" 5bc874de833464f185771142446a0dcce293f1d4b94ded177eebb9fdc4f8c879

unpack_apk() { # APK DESTDIR
  mkdir -p "$2"
  tar -xzf "$1" -C "$2" --ignore-zeros 2>/dev/null || true
}

# ---- kernel (IPv6 built in; the stock kernel is CONFIG_IPV6=m) ----
if [ -n "${PI4_GW_KERNEL_IMAGE:-}" ]; then
  cp "$PI4_GW_KERNEL_IMAGE" "$OUT/Image"
elif [ ! -f "$OUT/Image" ] || [ "${PI4_GW_REBUILD_KERNEL:-}" = 1 ]; then
  CC=${CROSS_COMPILE:-aarch64-none-linux-gnu-}
  command -v "${CC}gcc" >/dev/null || {
    echo "pi4-gateway-fixture: need ${CC}gcc on PATH (ARM aarch64-none-linux-gnu toolchain)" >&2
    exit 1
  }
  KSRC=${PI4_GW_KERNEL_SRC:-$OUT/linux-rpi}
  if [ ! -d "$KSRC/.git" ]; then
    git clone --depth 1 --single-branch -b rpi-6.18.y --filter=blob:none \
      https://github.com/raspberrypi/linux "$KSRC"
  fi
  git -C "$KSRC" checkout 7b0090ac2e6ef164e94320a1a8e1617f542510f7
  make -C "$KSRC" ARCH=arm64 CROSS_COMPILE="$CC" bcm2711_defconfig
  # Config delta vs bcm2711_defconfig: IPv6 and the BME280 IIO chain are
  # =m upstream (unusable without modules); build them in.
  "$KSRC/scripts/config" --file "$KSRC/.config" \
    --enable IPV6 \
    --enable BMP280 --enable BMP280_I2C \
    --enable IIO --enable IIO_BUFFER --enable IIO_TRIGGERED_BUFFER --enable KFIFO_BUF \
    --enable REGMAP --enable REGMAP_I2C \
    --enable I2C_BCM2835 --enable I2C_CHARDEV
  make -C "$KSRC" ARCH=arm64 CROSS_COMPILE="$CC" olddefconfig
  grep -q '^CONFIG_IPV6=y' "$KSRC/.config" || { echo "CONFIG_IPV6=y missing after olddefconfig" >&2; exit 1; }
  make -C "$KSRC" ARCH=arm64 CROSS_COMPILE="$CC" -j"$(nproc)" Image
  cp "$KSRC/arch/arm64/boot/Image" "$OUT/Image"
fi

# ---- initramfs ----
BIN=${SBC_EMU_BIN:-$ROOT/target/release/sbc-emu}
if [ ! -x "$BIN" ]; then
  cargo build --release -q -p sbc-emu
fi
python3 -I -c 'import sys, tarfile
t = tarfile.open(sys.argv[1], "r:gz", ignore_zeros=True)
open(sys.argv[2], "wb").write(t.extractfile("bin/busybox.static").read())' \
  "$PKGS/busybox-static-1.36.1-r31.apk" "$OUT/busybox.static"
chmod +x "$OUT/busybox.static"
"$BIN" mkinitramfs --busybox "$OUT/busybox.static" -o "$OUT/base-initramfs.cpio"

RF=$OUT/rootfs
rm -rf "$RF"
mkdir -p "$RF"
# dev nodes cannot be created unprivileged; the guest init mounts
# devtmpfs over /dev at boot, so a partial unpack is fine.
(cd "$RF" && cpio -id --quiet < "$OUT/base-initramfs.cpio") || true

A=$OUT/apk-x
rm -rf "$A"
mkdir -p "$A/openssl" "$A/libssl3" "$A/libcrypto3" "$A/musl" "$A/ca"
unpack_apk "$PKGS/openssl-3.3.7-r0.apk" "$A/openssl"
unpack_apk "$PKGS/libssl3-3.3.7-r0.apk" "$A/libssl3"
unpack_apk "$PKGS/libcrypto3-3.3.7-r0.apk" "$A/libcrypto3"
unpack_apk "$PKGS/musl-1.2.5-r4.apk" "$A/musl"
unpack_apk "$PKGS/ca-certificates-bundle-20261020-r0.apk" "$A/ca"

mkdir -p "$RF/lib" "$RF/usr/bin" "$RF/etc/ssl/certs"
cp "$A/musl/lib/ld-musl-aarch64.so.1" "$RF/lib/"
cp "$A/libssl3/lib/libssl.so.3" "$RF/lib/"
cp "$A/libcrypto3/lib/libcrypto.so.3" "$RF/lib/"
cp "$A/openssl/usr/bin/openssl" "$RF/usr/bin/openssl"
cp "$A/libcrypto3/etc/ssl/openssl.cnf" "$RF/etc/ssl/openssl.cnf"
cp "$A/ca/etc/ssl/certs/ca-certificates.crt" "$RF/etc/ssl/cert.pem"
chmod +x "$RF/usr/bin/openssl" "$RF/lib/ld-musl-aarch64.so.1"

# sntpdate: the guest clock starts at the epoch, which fails TLS
# certificate validation; BusyBox ships no ntpdate applet. Build the
# tiny static SNTP client (scripts/pi4-gateway-sntp.c) if a cross
# compiler is available (the kernel build already needs one).
CC=${CROSS_COMPILE:-aarch64-none-linux-gnu-}
if command -v "${CC}gcc" >/dev/null; then :;
elif [ -x "$HOME/.cache/tc-aarch64/bin/${CC}gcc" ]; then CC="$HOME/.cache/tc-aarch64/bin/${CC}";
fi
if [ -x "${CC}gcc" ]; then
  "${CC}gcc" -static -O2 -o "$RF/bin/sntpdate" "$ROOT/scripts/pi4-gateway-sntp.c" \
    || echo "pi4-gateway-fixture: sntpdate build failed (guest clock will stay at epoch)" >&2
else
  echo "pi4-gateway-fixture: no ${CC}gcc; skipping sntpdate (guest clock will stay at epoch)" >&2
fi

cat > "$RF/udhcpc.script" <<'EOF'
#!/bin/sh
case "$1" in
  bound|renew)
    ifconfig $interface $ip netmask $mask up 2>/dev/null
    route add default gw $router 2>/dev/null
    : > /etc/resolv.conf
    for d in $dns; do echo "nameserver $d" >> /etc/resolv.conf; done
    echo "LEASE ip=$ip mask=$mask router=$router dns=$dns server=$server" > /tmp/lease
    ;;
esac
exit 0
EOF
cp "$RF/udhcpc.script" "$RF/etc/udhcpc.script"
chmod +x "$RF/udhcpc.script" "$RF/etc/udhcpc.script"

cat > "$RF/bin/httpsget" <<'EOF'
#!/bin/sh
# httpsget HOST [PATH] — HTTPS GET with certificate validation (OpenSSL
# in this initramfs). Body goes to stdout, handshake diagnostics to
# stderr; exit status is OpenSSL's (nonzero if verification fails).
host=$1; path=${2:-/}
printf 'GET %s HTTP/1.0\r\nHost: %s\r\nConnection: close\r\n\r\n' "$path" "$host" \
  | /usr/bin/openssl s_client -connect "$host:443" -servername "$host" -verify_return_error
EOF
chmod +x "$RF/bin/httpsget"

python3 - "$RF/init" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
s = s.replace('exec setsid -c /bin/sh -l <$I >$T 2>&1',
'''case "$(cat /proc/cmdline)" in *ttyS0*) T=/dev/ttyS0; I=/dev/ttyS0;; esac
ifconfig lo up 2>/dev/null
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do ifconfig eth0 up 2>/dev/null && break; sleep 1; done
[ -w /proc/sys/net/ipv6/conf/eth0/accept_ra ] && echo 1 > /proc/sys/net/ipv6/conf/eth0/accept_ra
udhcpc -i eth0 -n -q -t 3 -T 2 -s /udhcpc.script >/dev/null 2>&1
[ -x /bin/sntpdate ] && sntpdate pool.ntp.org time.google.com >>$T 2>&1
echo SBCNET_READY >$T
exec setsid -c /bin/sh -l <$I >$T 2>&1''')
open(p, 'w').write(s)
PY
chmod +x "$RF/init"

(cd "$RF" && find . -print0 | cpio --null -o -H newc --quiet) > "$OUT/initramfs-gateway.cpio"
echo "pi4-gateway-fixture: built" >&2
sha256sum "$OUT/Image" "$OUT/initramfs-gateway.cpio"
ls -lh "$OUT/Image" "$OUT/initramfs-gateway.cpio"
