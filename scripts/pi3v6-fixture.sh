#!/bin/sh
# Pi 3 IPv6 guest fixture for `--net gateway` (round 3, worker G).
#
# Adaptation, not a rebuild: the Pi 4 gateway fixture kernel
# (scripts/pi4-gateway-fixture.sh: raspberrypi/linux rpi-6.18.y
# bcm2711_defconfig + CONFIG_IPV6=y, DWC2 + lan78xx + smsc95xx built
# in) boots unchanged on the emulator's bcm2837 machine for the
# 3B+ (LAN7800) and 3B (LAN9500) — proven by the pi3v6-* cells
# (SLAAC/DNS64/NAT64/HTTPS, normal + taskset -c 0-7). A Pi3-specific
# kernel build was not produced: the source clone + objects need
# several GB and this host had 1.3 GB free on / (round-3 budget);
# the task's cheaper-equivalent path (try the Pi 4 fixture kernel
# on bcm2837 first) succeeded on the first cell, so no kernel build
# was needed. What a shipped Pi3 fixture still owes: a
# bcm2837-oriented defconfig build (or the Pi4 defconfig trimmed)
# verified on real Pi3 hardware shapes (--smp 4, KMS), and modules
# for the stock firmware kernel path stay absent (CONFIG_IPV6=m).
#
# Usage: sh scripts/pi3v6-fixture.sh [SRCDIR] [OUTDIR]
#   SRCDIR default cache/pi4-gateway (run pi4-gateway-fixture.sh
#   there first if the artifacts are missing)
#   OUTDIR default cache/pi3v6
# Copies Image + initramfs-gateway.cpio and prints their sha256.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SRC=${1:-$ROOT/cache/pi4-gateway}
OUT=${2:-$ROOT/cache/pi3v6}
for f in Image initramfs-gateway.cpio; do
  [ -f "$SRC/$f" ] || { echo "pi3v6-fixture: $SRC/$f missing (build the Pi4 gateway fixture first)" >&2; exit 1; }
done
mkdir -p "$OUT"
cp "$SRC/Image" "$OUT/Image"
cp "$SRC/initramfs-gateway.cpio" "$OUT/initramfs-gateway.cpio"
echo "pi3v6-fixture: Pi4 IPv6 kernel + gateway initramfs staged for bcm2837 (3b+/3b proven)" >&2
sha256sum "$OUT/Image" "$OUT/initramfs-gateway.cpio"
ls -lh "$OUT/Image" "$OUT/initramfs-gateway.cpio"
