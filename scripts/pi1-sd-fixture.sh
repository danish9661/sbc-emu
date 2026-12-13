#!/bin/sh
# A minimal Pi 1 (BCM2835) SD card image for the sdhost media proof:
# an MBR disk with one 64 MiB FAT32 partition (at 1 MiB, type 0x0c,
# the scripts/pi5-sd-fixture.sh pattern) holding MARKER.TXT and, when
# staged, the round-6 modules initramfs (pi1-initramfs-modules.cpio
# from cache/pi1, built by scripts/pi1-modules-fixture.sh). When the
# stock kernel is staged the card also carries the kernel plus
# config.txt/cmdline.txt, making it a firmware-style boot card: --sd
# with no --kernel boots kernel.img + the initramfs named in
# config.txt (scripts/pi1-sdboot.txt). The direct-boot media cell
# (scripts/pi1-sd.txt) is unaffected by the extra files.
#   scripts/pi1-sd-fixture.sh [OUT]      (default cache/pi1/pi1-sd.img;
#                                         source dir $SBC_PI1_SRC,
#                                         default cache/pi1)
#   sbc-emu run --board pi1b --model zerow --kernel cache/pi1/kernel.img \
#     --initrd cache/pi1/pi1-initramfs-modules.cpio --sd cache/pi1/pi1-sd.img \
#     --net none --script scripts/pi1-sd.txt --timeout 600
#   sbc-emu run --board pi1b --model zerow --sd cache/pi1/pi1-sd.img \
#     --net none --script scripts/pi1-sdboot.txt --timeout 600
set -eu
OUT=${1:-cache/pi1/pi1-sd.img}
SRC=${SBC_PI1_SRC:-cache/pi1}
command -v mformat >/dev/null && command -v mcopy >/dev/null || { echo "pi1-sd-fixture: mtools (mformat/mcopy) not found" >&2; exit 1; }
command -v sfdisk >/dev/null || { echo "pi1-sd-fixture: sfdisk not found" >&2; exit 1; }
mkdir -p "$(dirname "$OUT")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM
printf 'PI1_SD_MARKER_42 pi1 sdhost media proof\n' > "$work/MARKER.TXT"
files="MARKER.TXT"
if [ -f "$SRC/pi1-initramfs-modules.cpio" ]; then
  cp "$SRC/pi1-initramfs-modules.cpio" "$work/pi1-initramfs-modules.cpio"
  files="$files pi1-initramfs-modules.cpio"
else
  echo "pi1-sd-fixture: $SRC/pi1-initramfs-modules.cpio not staged, marker only" >&2
fi
if [ -f "$SRC/kernel.img" ]; then
  # Firmware-style boot files (read back by bcm2837::pi1::read_sd_boot when
  # --sd is given without --kernel): the 32-bit zImage, config.txt naming
  # it and the modules initramfs, cmdline.txt with the PL011 console (the
  # direct-boot DEFAULT_CMDLINE). initramfs sits in [all] so every model
  # boots the same card; kernel= needs no arm_64bit line (the Pi 1
  # firmware's kernel32_default).
  cp "$SRC/kernel.img" "$work/kernel.img"
  cat > "$work/config.txt" <<'EOF'
# Pi 1 (BCM2835) firmware-style boot card (scripts/pi1-sd-fixture.sh)
kernel=kernel.img
[all]
initramfs pi1-initramfs-modules.cpio
EOF
  printf '%s\n' 'console=ttyAMA0,115200 earlycon=pl011,mmio32,0x20201000 rdinit=/init loglevel=6' > "$work/cmdline.txt"
  files="$files kernel.img config.txt cmdline.txt"
else
  echo "pi1-sd-fixture: $SRC/kernel.img not staged, media-only card" >&2
fi
# 2048 sectors of offset + 131072 sectors (64 MiB) of FAT32 partition;
# mtools' @@offset is in bytes, hence 2048*512 below
part_sectors=131072
off_bytes=$((2048 * 512))
rm -f "$OUT"
truncate -s $(( (2048 + part_sectors) * 512 )) "$OUT"
printf 'label: dos\nunit: sectors\nstart=2048, size=%s, type=c, bootable\n' "$part_sectors" | sfdisk -q "$OUT"
mformat -i "$OUT"@@$off_bytes -F -T "$part_sectors" ::
for f in $files; do
  mcopy -i "$OUT"@@$off_bytes "$work/$f" "::$f"
done
echo "$OUT"
ls -lh "$OUT"
