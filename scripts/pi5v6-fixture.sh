#!/bin/sh
# Stage the Pi 5 IPv6 fixture guest (round 7, worker P): the Pi 4
# IPv6 fixture kernel (cache/pi4-gateway/Image; its built-in Cadence
# MACB + clk-rp1/pinctrl-rp1 + brcmstb PCIe drivers bind the RP1 GEM
# on bcm2712 — no kernel rebuild needed) + the board dtb
# (cache/pi5/bcm2712-rpi-5-b.dtb) + the gateway initramfs repacked
# with the shell on the Pi 5 debug UART (ttyAMA10; the Pi 4
# initramfs init hardcodes ttyAMA0). Output: cache/pi5v6/.
#   sh scripts/pi5v6-fixture.sh
#   sbc-emu run --board pi5 --kernel cache/pi5v6/Image \
#     --dtb cache/pi5v6/bcm2712-rpi-5-b.dtb \
#     --initrd cache/pi5v6/initramfs-gateway.cpio \
#     --net gateway --gateway-url ws://127.0.0.1:5041/api/network-gateway \
#     --script scripts/pi5v6-slaac.txt --timeout 600
set -eu
GW=${GW:-cache/pi4-gateway}
PI5=${PI5:-cache/pi5}
OUT=${OUT:-cache/pi5v6}
mkdir -p "$OUT"
cp "$GW/Image" "$OUT/Image"
cp "$PI5/bcm2712-rpi-5-b.dtb" "$OUT/bcm2712-rpi-5-b.dtb"
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
(cd "$T" && cpio -idm --quiet < "$OLDPWD/$GW/initramfs-gateway.cpio")
sed -i 's|T=/dev/ttyAMA0|T=/dev/ttyAMA10|; s|I=/dev/ttyAMA0|I=/dev/ttyAMA10|' "$T/init"
(cd "$T" && find . -print0 | cpio --null -o -H newc 2>/dev/null) > "$OUT/initramfs-gateway.cpio"
echo "staged: $OUT/Image $OUT/bcm2712-rpi-5-b.dtb $OUT/initramfs-gateway.cpio"
