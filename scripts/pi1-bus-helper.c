/* Pi 1 (BCM2835) bus-transfer helper for the guest, no libc.
 *
 * Why this exists: the stock firmware kernel (cache/pi1/kernel.img,
 * Linux 6.18.50+ armv6) ships i2c-bcm2835, spi-bcm2835, i2c-dev, spidev
 * and dwc2 as modules, and the initramfs carries no modules, so the
 * guest exposes no /dev/i2c-* or /dev/spidev* node (verified by boot:
 * /sys/bus/i2c/devices and /sys/bus/spi/devices are empty). This helper
 * therefore drives the BSC1/SPI0 registers directly through /dev/mem --
 * the same register sequence the kernel drivers issue -- which proves
 * the emulator's controller models and the attached BME280/MCP3008
 * end to end, without claiming an i2c-dev/spidev interface.
 *
 * Cross-build (no ARM gcc and no ARM-capable GNU ld in this
 * environment; clang + rustup's multi-target ld.lld are used with raw
 * syscalls, the result is a static ARMv6 EABI binary):
 *   LLDBIN=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/gcc-ld
 *   clang --target=armv6-unknown-linux-gnueabihf -march=armv6 -marm \
 *     -mfloat-abi=soft -nostdlib -static -B$LLDBIN -fuse-ld=lld \
 *     -Wl,-e,_start -Os -o pi1bus pi1-bus-helper.c
 * Pack into a copy of cache/pi1/pi1-initramfs.cpio at /bin/pi1bus and
 * boot with scripts/pi1-bus-i2c.txt / scripts/pi1-bus-spi.txt.
 *
 * Markers printed: I2C_ID=60 (BME280 chip-id reg 0xD0), I2C_NACK=OK
 * (address 0x77 ERR|DONE), SPI_CH2=512 (MCP3008 CH2 at 1.65 V of 3.3 V).
 *
 * Modes (argv[1]; default/`mem` keeps the /dev/mem behaviour above):
 *   pi1bus i2cdev  -- /dev/i2c-1 via i2c-dev: I2C_SLAVE to 0x76, write
 *                     reg 0xD0, read chip-id (I2CDEV_ID=60), then an
 *                     i2cdetect-style ACK scan of 0x08..0x77 printing
 *                     the responding addresses (I2CDEV_SCAN=...76...).
 *   pi1bus spidev  -- /dev/spidev0.0: SPI_IOC_RD_MODE (SPIDEV_MODE=),
 *                     one SPI_IOC_MESSAGE(3) transfer of the MCP3008
 *                     single-ended CH2 command (SPIDEV_CH2=512).
 * These prove the kernel-driver path (scripts/pi1-modules-fixture.sh
 * loads i2c-bcm2835/i2c-dev/spi-bcm2835/spidev) rather than the raw
 * register path; the /dev/mem mode is kept intact for the round-2 cells.
 */
typedef unsigned int u32;
typedef unsigned char u8;

static long sys6(long n, long a, long b, long c, long d, long e, long f)
{
    register long r7 asm("r7") = n;
    register long r0 asm("r0") = a;
    register long r1 asm("r1") = b;
    register long r2 asm("r2") = c;
    register long r3 asm("r3") = d;
    register long r4 asm("r4") = e;
    register long r5 asm("r5") = f;
    asm volatile("svc 0" : "+r"(r0) : "r"(r1), "r"(r2), "r"(r3), "r"(r4), "r"(r5), "r"(r7) : "memory");
    return r0;
}

#define SYS_exit 1
#define SYS_read 3
#define SYS_write 4
#define SYS_ioctl 54
#define SYS_openat 322
#define SYS_mmap2 192

static void emit(const char *s, unsigned long n)
{
    sys6(SYS_write, 1, (long)s, (long)n, 0, 0, 0);
}
static void puts(const char *s)
{
    unsigned long n = 0;
    while (s[n])
        n++;
    emit(s, n);
}
static void puthex2(u32 v)
{
    const char *h = "0123456789abcdef";
    char b[2];
    b[0] = h[(v >> 4) & 15];
    b[1] = h[v & 15];
    emit(b, 2);
}
static void putdec(u32 v)
{
    char b[12];
    int i = 0;
    if (!v)
        b[i++] = '0';
    char t[12];
    int j = 0;
    while (v) {
        t[j++] = (char)('0' + v % 10);
        v /= 10;
    }
    while (j)
        b[i++] = t[--j];
    emit(b, (unsigned long)i);
}

static volatile u32 *map_phys(int fd, u32 phys)
{
    /* mmap2 offset is in 4 KiB pages on ARM. */
    long r = sys6(SYS_mmap2, 0, 4096, 3 /* PROT_READ|WRITE */, 1 /* MAP_SHARED */, fd, phys >> 12);
    if (r < 0 && r > -4096)
        return 0;
    return (volatile u32 *)r;
}

#define BSC_C 0
#define BSC_S 1
#define BSC_DLEN 2
#define BSC_A 3
#define BSC_FIFO 4
#define BSC_DONE (1u << 1)
#define BSC_ERR (1u << 8)

static int wait_done(volatile u32 *bsc)
{
    for (long i = 0; i < 1000000; i++) {
        if (bsc[BSC_S] & BSC_DONE)
            return 0;
    }
    return -1;
}

static int i2c_test(volatile u32 *bsc)
{
    int fails = 0;
    /* Register-pointer write: reg 0xD0 to BME280 at 0x76. Order is the
     * kernel driver's: ST first, then the FIFO byte when TXW. */
    bsc[BSC_A] = 0x76;
    bsc[BSC_DLEN] = 1;
    bsc[BSC_C] = 1u << 7; /* ST */
    bsc[BSC_FIFO] = 0xd0;
    if (wait_done(bsc) || (bsc[BSC_S] & BSC_ERR)) {
        puts("I2C_PTR=FAIL\n");
        fails++;
    } else {
        puts("I2C_PTR=OK\n");
    }
    bsc[BSC_S] = BSC_DONE; /* clear DONE */
    /* Repeated-start read of the chip-id register. */
    bsc[BSC_DLEN] = 1;
    bsc[BSC_C] = (1u << 7) | 1; /* ST|READ */
    if (wait_done(bsc) || (bsc[BSC_S] & BSC_ERR)) {
        puts("I2C_ID=FAIL\n");
        fails++;
    } else {
        u32 id = bsc[BSC_FIFO] & 0xff;
        puts("I2C_ID=");
        puthex2(id);
        puts("\n");
        if (id != 0x60)
            fails++;
    }
    /* A missing device must NACK: ERR|DONE at 0x77. */
    bsc[BSC_S] = BSC_DONE | BSC_ERR;
    bsc[BSC_A] = 0x77;
    bsc[BSC_DLEN] = 1;
    bsc[BSC_C] = (1u << 7) | 1;
    if (wait_done(bsc)) {
        puts("I2C_NACK=TIMEOUT\n");
        fails++;
    } else if (bsc[BSC_S] & BSC_ERR) {
        puts("I2C_NACK=OK\n");
    } else {
        puts("I2C_NACK=FAIL\n");
        fails++;
    }
    return fails;
}

#define SPI_CS 0
#define SPI_FIFO 1

static int spi_test(volatile u32 *spi, volatile u32 *gpio)
{
    int fails = 0;
    /* Assert CE0 the way spi-bcm2835 with cs-gpios does: GPIO8 becomes
     * an output (GPFSEL0 pin8 field = 001) and is driven low (GPCLR0);
     * the pin otherwise sits at its pull-up, i.e. deasserted. */
    gpio[0] = 1u << 24;  /* GPFSEL0: pin 8 output */
    gpio[0x28 / 4] = 1u << 8; /* GPCLR0: pin 8 low = CE0 asserted */
    /* TA|INTD, then the MCP3008 single-ended CH2 command
     * (start=0x40, single=0x20, ch2<<2=0x08). */
    spi[SPI_CS] = (1u << 7) | (1u << 9);
    spi[SPI_FIFO] = 0x68;
    u32 z = spi[SPI_FIFO];
    (void)z;
    spi[SPI_FIFO] = 0;
    u32 r0 = spi[SPI_FIFO] & 0xff;
    spi[SPI_FIFO] = 0;
    u32 r1 = spi[SPI_FIFO] & 0xff;
    spi[SPI_CS] = 0;        /* TA off */
    gpio[0x1c / 4] = 1u << 8; /* GPSET0: pin 8 high = CE0 released */
    u32 v = (r0 << 2) | (r1 >> 6);
    puts("SPI_CH2=");
    putdec(v);
    puts("\n");
    if (v != 512)
        fails++;
    return fails;
}

static int streq(const char *a, const char *b)
{
    while (*a && *a == *b) {
        a++;
        b++;
    }
    return *a == *b;
}

/* ---- /dev/i2c-1 mode (i2c-dev driver loaded by the modules fixture) ---- */
struct i2c_msg {
    unsigned short addr;
    unsigned short flags;
    unsigned short len;
    unsigned char *buf;
};
struct i2c_rdwr_data {
    struct i2c_msg *msgs;
    u32 nmsgs;
};
#define I2C_SLAVE 0x0703u
#define I2C_RDWR 0x0707u
#define I2C_M_RD 0x0001u

static int i2cdev_test(void)
{
    int fails = 0;
    long fd = sys6(SYS_openat, -100, (long)"/dev/i2c-1", 2 /* O_RDWR */, 0, 0, 0);
    if (fd < 0) {
        puts("I2CDEV_OPEN=FAIL\n");
        return 1;
    }
    puts("I2CDEV_OPEN=OK\n");
    /* I2C_SLAVE 0x76, write the chip-id register pointer, read it back. */
    if (sys6(SYS_ioctl, fd, I2C_SLAVE, 0x76, 0, 0, 0) < 0) {
        puts("I2CDEV_SLAVE=FAIL\n");
        fails++;
    } else {
        unsigned char reg = 0xd0;
        unsigned char id = 0;
        if (sys6(SYS_write, fd, (long)&reg, 1, 0, 0, 0) != 1 ||
            sys6(SYS_read, fd, (long)&id, 1, 0, 0, 0) != 1) {
            puts("I2CDEV_ID=FAIL\n");
            fails++;
        } else {
            puts("I2CDEV_ID=");
            puthex2(id);
            puts("\n");
            if (id != 0x60)
                fails++;
        }
    }
    /* i2cdetect-equivalent ACK scan: I2C_SLAVE + one-byte read probes
     * 0x08..0x77 (the same transfer shape as the chip-id read above;
     * an I2C_RDWR one-message read probe was tried first and the guest
     * kernel rejected every probe, including at 0x76 -- boot evidence
     * in the round-6 notes -- so the scan uses the proven SLAVE path). */
    puts("I2CDEV_SCAN=");
    int found76 = 0;
    for (u32 a = 0x08; a <= 0x77; a++) {
        unsigned char b = 0;
        if (sys6(SYS_ioctl, fd, I2C_SLAVE, a, 0, 0, 0) < 0)
            continue;
        if (sys6(SYS_read, fd, (long)&b, 1, 0, 0, 0) == 1) {
            if (a == 0x76)
                found76 = 1;
            puthex2(a);
            puts(",");
        }
    }
    puts("\n");
    if (!found76) {
        puts("I2CDEV_SCAN76=FAIL\n");
        fails++;
    } else {
        puts("I2CDEV_SCAN76=OK\n");
    }
    puts(fails ? "PI1BUS_I2CDEV=FAIL\n" : "PI1BUS_I2CDEV=OK\n");
    return fails;
}

/* ---- /dev/spidev0.0 mode (spidev driver loaded by the modules fixture) ---- */
struct spi_ioc_transfer {
    unsigned long long tx_buf;
    unsigned long long rx_buf;
    u32 len;
    u32 speed_hz;
    unsigned short delay_usecs;
    unsigned char bits_per_word;
    unsigned char cs_change;
    u32 pad;
};
#define SPI_IOC_RD_MODE 0x80016b01u  /* _IOR('k',1,u8) */
#define SPI_IOC_RD_MODE32 0x80046b03u /* _IOR('k',3,u32) */
#define SPI_IOC_MESSAGE3 0x40606b00u /* _IOW('k',0,3*sizeof(transfer)): dir|96<<16|'k'<<8|0 */

static int spidev_test(void)
{
    int fails = 0;
    long fd = sys6(SYS_openat, -100, (long)"/dev/spidev0.0", 2 /* O_RDWR */, 0, 0, 0);
    if (fd < 0) {
        puts("SPIDEV_OPEN=FAIL\n");
        return 1;
    }
    puts("SPIDEV_OPEN=OK\n");
    {
        unsigned char mode = 0xff;
        u32 mode32 = 0xffffffffu;
        long r = sys6(SYS_ioctl, fd, SPI_IOC_RD_MODE, (long)&mode, 0, 0, 0);
        if (r == 0) {
            puts("SPIDEV_MODE=");
            putdec(mode);
            puts("\n");
        } else if (sys6(SYS_ioctl, fd, SPI_IOC_RD_MODE32, (long)&mode32, 0, 0, 0) == 0) {
            puts("SPIDEV_MODE=");
            putdec(mode32);
            puts("\n");
        } else {
            puts("SPIDEV_MODE=FAIL\n");
            fails++;
        }
    }
    {
        unsigned char tx[3] = { 0x68, 0, 0 }; /* start|single|CH2<<2 */
        unsigned char rx[3] = { 0, 0, 0 };
        struct spi_ioc_transfer t[3];
        for (int i = 0; i < 3; i++) {
            t[i].tx_buf = (unsigned long long)(unsigned long)&tx[i];
            t[i].rx_buf = (unsigned long long)(unsigned long)&rx[i];
            t[i].len = 1;
            t[i].speed_hz = 1000000;
            t[i].delay_usecs = 0;
            t[i].bits_per_word = 8;
            t[i].cs_change = 0;
            t[i].pad = 0;
        }
        long xr = sys6(SYS_ioctl, fd, SPI_IOC_MESSAGE3, (long)t, 0, 0, 0);
        if (xr < 0) {
            puts("SPIDEV_XFER=FAIL err=");
            putdec((u32)(-xr));
            puts(" rx=");
            puthex2(rx[0]);
            puthex2(rx[1]);
            puthex2(rx[2]);
            puts("\n");
            fails++;
        } else {
            u32 v = ((u32)rx[1] << 2) | ((u32)rx[2] >> 6);
            puts("SPIDEV_CH2=");
            putdec(v);
            puts("\n");
            if (v != 512)
                fails++;
        }
    }
    puts(fails ? "PI1BUS_SPIDEV=FAIL\n" : "PI1BUS_SPIDEV=OK\n");
    return fails;
}

static int mem_main(void)
{
    int fails = 1;
    long fd = sys6(SYS_openat, -100 /* AT_FDCWD */, (long)"/dev/mem", 2 /* O_RDWR */, 0, 0, 0);
    if (fd < 0) {
        puts("DEVMEM=FAIL\n");
        sys6(SYS_exit, 1, 0, 0, 0, 0, 0);
    }
    puts("DEVMEM=OK\n");
    volatile u32 *bsc1 = map_phys((int)fd, 0x20804000u);
    volatile u32 *spi0 = map_phys((int)fd, 0x20204000u);
    volatile u32 *gpio = map_phys((int)fd, 0x20200000u);
    if (!bsc1 || !spi0 || !gpio) {
        puts("MMAP=FAIL\n");
        sys6(SYS_exit, 1, 0, 0, 0, 0, 0);
    }
    puts("MMAP=OK\n");
    fails = i2c_test(bsc1);
    fails += spi_test(spi0, gpio);
    puts(fails ? "PI1BUS=FAIL\n" : "PI1BUS=OK\n");
    sys6(SYS_exit, fails ? 1 : 0, 0, 0, 0, 0, 0);
    return fails;
}

void start_c(long *sp)
{
    long argc = sp[0];
    char **argv = (char **)(sp + 1);
    const char *mode = argc > 1 ? argv[1] : 0;
    int fails;
    if (mode && streq(mode, "i2cdev"))
        fails = i2cdev_test();
    else if (mode && streq(mode, "spidev"))
        fails = spidev_test();
    else
        fails = mem_main();
    sys6(SYS_exit, fails ? 1 : 0, 0, 0, 0, 0, 0);
}

/* Entry trampoline: at exec the kernel leaves argc/argv on the stack;
 * pass that pointer to start_c before any prologue shifts sp. */
__asm__(".text\n.global _start\n_start:\n\tmov r0, sp\n\tb start_c\n");
