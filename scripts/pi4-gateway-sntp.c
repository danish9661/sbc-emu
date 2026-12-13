/* sntpdate — minimal SNTP client for the gateway guest initramfs.
 *
 * The emulator's guest clock starts at the epoch, so TLS certificate
 * validation fails ("certificate is not yet valid") until something
 * sets the time. BusyBox in the shipped initramfs has no ntpdate
 * applet, so the fixture builds this tiny static client instead:
 * try each server argument in turn (NTP port 123/UDP), and on the
 * first reply set the system clock from its transmit timestamp.
 *
 * Usage: sntpdate SERVER [SERVER...]   (default: pool.ntp.org)
 * Exit:  0 when the clock was set, 1 when no server answered.
 */
#define _DEFAULT_SOURCE 1
#define _POSIX_C_SOURCE 200809L
#include <arpa/inet.h>
#include <errno.h>
#include <netdb.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#define NTP_UNIX_EPOCH_OFFSET 2208988800ULL

static int try_server(const char *host) {
    struct addrinfo hints, *res = NULL, *ai;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_DGRAM;
    if (getaddrinfo(host, "123", &hints, &res) != 0) return -1;
    for (ai = res; ai; ai = ai->ai_next) {
        int fd = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (fd < 0) continue;
        struct timeval tv;
        tv.tv_sec = 3;
        tv.tv_usec = 0;
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
        unsigned char req[48];
        memset(req, 0, sizeof req);
        req[0] = 0x23; /* LI=0, Version=4, Mode=3 (client) */
        if (connect(fd, ai->ai_addr, ai->ai_addrlen) == 0 &&
            send(fd, req, sizeof req, 0) == (ssize_t)sizeof req) {
            unsigned char resp[48];
            ssize_t n = recv(fd, resp, sizeof resp, 0);
            if (n >= 48) {
                uint32_t sec, frac;
                memcpy(&sec, resp + 40, 4);
                memcpy(&frac, resp + 44, 4);
                sec = ntohl(sec);
                frac = ntohl(frac);
                if (sec > 2208988800ULL) {
                    struct timeval now;
                    now.tv_sec = (time_t)(sec - NTP_UNIX_EPOCH_OFFSET);
                    now.tv_usec = (suseconds_t)((uint64_t)frac * 1000000ULL / 4294967296ULL);
                    if (settimeofday(&now, NULL) == 0) {
                        char buf[64];
                        time_t t = now.tv_sec;
                        struct tm tmv;
                        gmtime_r(&t, &tmv);
                        strftime(buf, sizeof buf, "%Y-%m-%d %H:%M:%S UTC", &tmv);
                        printf("sntpdate: clock set to %s from %s\n", buf, host);
                        close(fd);
                        freeaddrinfo(res);
                        return 0;
                    }
                }
            }
        }
        close(fd);
    }
    freeaddrinfo(res);
    return -1;
}

int main(int argc, char **argv) {
    static const char *def[] = {"pool.ntp.org"};
    const char **servers = (const char **)argv + 1;
    int n = argc - 1;
    if (n <= 0) { servers = def; n = 1; }
    for (int i = 0; i < n; i++) {
        if (try_server(servers[i]) == 0) return 0;
        fprintf(stderr, "sntpdate: no reply from %s\n", servers[i]);
    }
    return 1;
}
