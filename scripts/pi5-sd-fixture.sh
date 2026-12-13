#!/bin/sh
# A minimal Raspberry Pi 5 SD card for the browser/native SD-boot proof: an MBR disk with one
# 64 MiB FAT32 boot partition (at 1 MiB, type 0x0c) holding config.txt, cmdline.txt,
# kernel_2712.img (the stock kernel_2712.img, gzip'd as Raspberry Pi OS ships it),
# initramfs_2712 and bcm2712-rpi-5-b.dtb, all from cache/pi5 (stage them as in
# scripts/pi5-kernel.txt: the stock kernel and device tree from the OS image, and a
# mkinitramfs --board pi5 initramfs). The card boots to the BusyBox shell on the debug
# UART (ttyAMA10) with no root filesystem, exactly like the direct boot; it exists so the
# firmware-style read (config.txt sections, kernel_2712.img first) is exercised.
#   sbc-emu run --board pi5 --sd cache/pi5-sd/pi5-sd.img --script scripts/pi5-kernel.txt --timeout 300
#   SBC_SD=cache/pi5-sd/pi5-sd.img node tools/wasm-smoke-pi5.mjs
# Usage: scripts/pi5-sd-fixture.sh [OUT]   (default cache/pi5-sd/pi5-sd.img; the kernel
# cache is $SBC_PI5_SRC, default cache/pi5)
set -eu
OUT=${1:-cache/pi5-sd/pi5-sd.img}
SRC=${SBC_PI5_SRC:-cache/pi5}
for f in Image bcm2712-rpi-5-b.dtb initramfs.cpio; do
  [ -f "$SRC/$f" ] || { echo "pi5-sd-fixture: $SRC/$f missing (stage cache/pi5 as in scripts/pi5-kernel.txt:16-20)" >&2; exit 1; }
done
command -v mformat >/dev/null && command -v mcopy >/dev/null || { echo "pi5-sd-fixture: mtools (mformat/mcopy) not found" >&2; exit 1; }
command -v sfdisk >/dev/null || { echo "pi5-sd-fixture: sfdisk not found" >&2; exit 1; }
mkdir -p "$(dirname "$OUT")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM
printf '[pi5]\nauto_initramfs=1\n' > "$work/config.txt"
printf 'console=ttyAMA10,115200 earlycon=pl011,mmio32,0x107d001000 rdinit=/init loglevel=6\n' > "$work/cmdline.txt"
gzip -9n -c "$SRC/Image" > "$work/kernel_2712.img"
cp "$SRC/initramfs.cpio" "$work/initramfs_2712"
cp "$SRC/bcm2712-rpi-5-b.dtb" "$work/bcm2712-rpi-5-b.dtb"
# 2048 sectors of offset + 131072 sectors (64 MiB) of FAT32 boot partition; mtools'
# @@offset is in bytes, hence 2048*512 below
part_sectors=131072
off_bytes=$((2048 * 512))
rm -f "$OUT"
truncate -s $(( (2048 + part_sectors) * 512 )) "$OUT"
printf 'label: dos\nunit: sectors\nstart=2048, size=%s, type=c, bootable\n' "$part_sectors" | sfdisk -q "$OUT"
mformat -i "$OUT"@@$off_bytes -F -T "$part_sectors" ::
for f in config.txt cmdline.txt kernel_2712.img initramfs_2712 bcm2712-rpi-5-b.dtb; do
  mcopy -i "$OUT"@@$off_bytes "$work/$f" "::$f"
done
echo "$OUT"
