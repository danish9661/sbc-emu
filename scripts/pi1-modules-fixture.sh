#!/bin/sh
# Pi 1 (BCM2835) module-carrying initramfs fixture: fetch the exact
# kernel modules for the staged stock kernel (cache/pi1/kernel.img,
# Linux 6.18.50+ armv6, sha256 28e4e4bd756564873602f5da45f8508ecea7eb08aa04621ddd3179c5fa0d6b49)
# from raspberrypi/firmware, verify them, and repack
# cache/pi1/pi1-initramfs-modules.cpio (the base pi1-initramfs.cpio is
# NOT clobbered: the new archive is the base cpio with an overlay cpio
# concatenated, which the kernel unpacks in order, later entries
# winning -- so the dev nodes survive unprivileged repacking).
#
# Why: the stock kernel ships i2c-bcm2835, spi-bcm2835, i2c-dev,
# spidev and dwc2 as modules and the base initramfs carries none, so
# the guest exposes no /dev/i2c-* or /dev/spidev* (round-2 register
# proofs in scripts/pi1-bus-i2c.txt worked around this via /dev/mem).
# This fixture stages the missing .ko files and an init snippet that
# insmods them (dep order from modules.dep: dwc2 depends on roles,
# the rest have no module deps -- i2c-core/spi/usb cores are built in,
# see modules.builtin in the same firmware directory) before the shell.
#
# Provenance (pinned, checksummed): raspberrypi/firmware commit
# f72c4f4291502627265132b98db5657608594d34 ("kernel: Bump to 6.18.50",
# 2026-09-11) -- the commit that published modules/6.18.50+/ for this
# exact kernel release; the directory was removed by the 6.18.52 bump
# (bead68681684), so master no longer carries it. Every .ko's vermagic
# is verified to be "6.18.50+ mod_unload modversions ARMv6 p2v8" (the
# decompressed kernel.img banner is "Linux version 6.18.50+ ... #2004
# Fri Sep 11 10:33:28 BST 2026", CONFIG_MODULES with modversions).
# Modules are shipped decompressed (.ko, not .ko.xz) so BusyBox
# insmod loads them regardless of CONFIG_MODULE_COMPRESS (the radxa-cm5
# fixture does the same).
#
# Prerequisites (staged by earlier rounds, gitignored):
#   cache/pi1/kernel.img            stock 6.18.50+ zImage (above sha)
#   cache/pi1/pi1-initramfs.cpio    base initramfs (busybox + init)
#   cache/pi1/busybox.static        (only the cpio's copy is used)
# Builds /bin/pi1bus from scripts/pi1-bus-helper.c with clang + lld
# (see that file's header; override with PI1BUS_BIN=/path to reuse).
# Needs: curl, xz, cpio, python3, clang, rustc (for the lld sysroot).
#   scripts/pi1-modules-fixture.sh [OUTDIR]   (default cache/pi1)
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:-$ROOT/cache/pi1}
mkdir -p "$OUT"
cd "$ROOT"

KERNEL_SHA=28e4e4bd756564873602f5da45f8508ecea7eb08aa04621ddd3179c5fa0d6b49
[ -f "$OUT/kernel.img" ] || { echo "pi1-modules-fixture: $OUT/kernel.img missing (stage the stock Pi1 kernel first)" >&2; exit 1; }
echo "$KERNEL_SHA  $OUT/kernel.img" | sha256sum -c --status || { echo "kernel.img: sha256 mismatch vs the pinned 6.18.50+ stock kernel" >&2; exit 1; }
[ -f "$OUT/pi1-initramfs.cpio" ] || { echo "pi1-modules-fixture: $OUT/pi1-initramfs.cpio missing (base initramfs)" >&2; exit 1; }

FW_COMMIT=f72c4f4291502627265132b98db5657608594d34
FW_BASE="https://raw.githubusercontent.com/raspberrypi/firmware/$FW_COMMIT/modules/6.18.50%2B"
VERMAGIC='6.18.50+ mod_unload modversions ARMv6 p2v8'

fetch_mod() { # REPO_PATH BASENAME SHA256
  dest="$OUT/modules/$2"
  mkdir -p "$OUT/modules"
  if ! { [ -f "$dest" ] && echo "$3  $dest" | sha256sum -c --status; }; then
    echo "fetching $2" >&2
    curl -fsSL --retry 3 --connect-timeout 15 --max-time 120 -o "$dest.part" "$FW_BASE/kernel/$1"
    mv "$dest.part" "$dest"
  fi
  echo "$3  $dest" | sha256sum -c --status || { echo "$2: checksum mismatch" >&2; exit 1; }
}
# Path under modules/6.18.50+/kernel/, basename, sha256 of the .ko.xz.
fetch_mod drivers/usb/roles/roles.ko.xz            roles.ko.xz        ff097a0262711bddff984ea896f3da83a5cb02f59a766c8e0a23bea31e391300
fetch_mod drivers/usb/dwc2/dwc2.ko.xz              dwc2.ko.xz         359cb117e38e28bd255e542b1d13a073c8e932d4da5ae3fd7eda89aefe9e66c7
fetch_mod drivers/i2c/busses/i2c-bcm2835.ko.xz     i2c-bcm2835.ko.xz  6abf4a9617893a33ddba11d7185fbd1617cfe3823b279cc93725e8db20cfe797
fetch_mod drivers/i2c/i2c-dev.ko.xz                i2c-dev.ko.xz      be161e9a23df11ac7f90bcc793024bf3dc289ad830b350b9d683dea209cb050f
fetch_mod drivers/spi/spi-bcm2835.ko.xz            spi-bcm2835.ko.xz  1411eba0c30b8006cedec48667bdcf1df229daec838e5720a2695d4136d798fa
fetch_mod drivers/spi/spidev.ko.xz                 spidev.ko.xz       bd18c9a3a0a77b6b9426895401176459fef040f222cb88a5ed10f7377e6485a9

for xz in "$OUT"/modules/*.ko.xz; do xz -dkf "$xz"; done
for ko in roles dwc2 i2c-bcm2835 i2c-dev spi-bcm2835 spidev; do
  grep -aqF "$VERMAGIC" "$OUT/modules/$ko.ko" || { echo "$ko.ko: vermagic is not '$VERMAGIC' (kernel release mismatch)" >&2; exit 1; }
done
echo "pi1-modules-fixture: vermagic OK ($VERMAGIC)" >&2

# ---- guest helper (/bin/pi1bus) ----
if [ -n "${PI1BUS_BIN:-}" ]; then
  cp "$PI1BUS_BIN" "$OUT/pi1bus"
elif command -v clang >/dev/null && command -v rustc >/dev/null; then
  LLDBIN=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/gcc-ld
  clang --target=armv6-unknown-linux-gnueabihf -march=armv6 -marm \
    -mfloat-abi=soft -nostdlib -static -B"$LLDBIN" -fuse-ld=lld \
    -Wl,-e,_start -Os -o "$OUT/pi1bus" "$ROOT/scripts/pi1-bus-helper.c"
else
  echo "pi1-modules-fixture: need clang+rustc to build pi1bus (or set PI1BUS_BIN)" >&2
  exit 1
fi
chmod +x "$OUT/pi1bus"

# ---- overlay rootfs: patched init + modules + helper ----
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/base"
(cd "$work/base" && cpio -id --quiet < "$OUT/pi1-initramfs.cpio") || true
[ -f "$work/base/init" ] || { echo "pi1-modules-fixture: base initramfs has no /init" >&2; exit 1; }

root="$work/root"
mkdir -p "$root/lib/modules/6.18.50+" "$root/bin"
for ko in roles dwc2 i2c-bcm2835 i2c-dev spi-bcm2835 spidev; do
  cp "$OUT/modules/$ko.ko" "$root/lib/modules/6.18.50+/"
done
cp "$OUT/pi1bus" "$root/bin/pi1bus"
chmod +x "$root/bin/pi1bus"

# Insert the insmod block after the devtmpfs mount (modules must load
# after /dev is mounted so their nodes appear; dep order: roles
# before dwc2 per modules.dep, the rest are dep-free).
python3 - "$work/base/init" "$root/init" <<'PY'
import sys
src, dst = sys.argv[1], sys.argv[2]
s = open(src).read()
block = """for m in roles dwc2 i2c-bcm2835 i2c-dev spi-bcm2835 spidev; do
  /bin/busybox insmod /lib/modules/6.18.50+/$m.ko 2>/dev/null && echo MOD_$m=OK || echo MOD_$m=FAIL
done
"""
anchor = "mount -t devtmpfs devtmpfs /dev 2>/dev/null\n"
assert anchor in s, "devtmpfs anchor not found in base init"
s = s.replace(anchor, anchor + block, 1)
open(dst, "w").write(s)
PY
chmod +x "$root/init"

(cd "$root" && find . -print0 | LC_ALL=C sort -z | cpio --null -o -H newc --quiet -R 0:0) > "$work/overlay.cpio"
cat "$OUT/pi1-initramfs.cpio" "$work/overlay.cpio" > "$OUT/pi1-initramfs-modules.cpio"
echo "pi1-modules-fixture: built" >&2
sha256sum "$OUT/pi1-initramfs-modules.cpio"
ls -lh "$OUT/pi1-initramfs-modules.cpio"
