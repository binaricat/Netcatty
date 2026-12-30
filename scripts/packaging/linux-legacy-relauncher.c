/*
 * Netcatty legacy Linux Electron restart compatibility entry.
 *
 * Protocol source: Electron v45.5.0's MIT-licensed
 * shell/browser/relauncher.cc and shell/browser/relauncher_linux.cc. The parent launches the old executable with
 * --type=relauncher --no-sandbox --- <argv>, exports a write-only pipe on fd 3,
 * and waits for one acknowledgement byte before it can call app.quit().
 *
 * This is not a general Electron helper: only the original installed Netcatty
 * path and this exact handshake are accepted. Never execute a supplied path
 * or pass the old command-line arguments on to the native program.
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>

/* EL8 headers predate pidfd_open. Both supported Linux ABIs use syscall
 * 434. A kernel without it must still fail closed before acknowledgement. */
#if !defined(SYS_pidfd_open) && (defined(__x86_64__) || defined(__aarch64__))
#define SYS_pidfd_open 434
#endif

#define OLD "/opt/Netcatty/netcatty"
#define HELPER "/usr/lib/netcatty/netcatty-legacy-relauncher"
#define NATIVE "/usr/lib/netcatty/netcatty"
#define SYNC_FD 3
#define WAIT_MS 30000

static int fail(const char *reason) {
    fprintf(stderr, "Netcatty legacy restart refused: %s\n", reason);
    return 1;
}

static int link_is(const char *path, const char *expected) {
    char value[PATH_MAX];
    ssize_t n = readlink(path, value, sizeof(value) - 1);
    if (n < 0) return 0;
    value[n] = '\0';
    return strcmp(value, expected) == 0;
}

static int trusted_executable(const char *path) {
    struct stat st;
    return stat(path, &st) == 0 && S_ISREG(st.st_mode) &&
           st.st_uid == 0 && !(st.st_mode & (S_IWGRP | S_IWOTH));
}

static int trusted_installed_path(const char *path) {
    const char *dirs[] = { "/usr", "/usr/lib", "/usr/lib/netcatty" };
    struct stat st;
    for (size_t i = 0; i < sizeof(dirs) / sizeof(dirs[0]); i++) {
        if (lstat(dirs[i], &st) || !S_ISDIR(st.st_mode) ||
            st.st_uid != 0 || (st.st_mode & (S_IWGRP | S_IWOTH))) return 0;
    }
    return lstat(path, &st) == 0 && S_ISREG(st.st_mode) &&
           st.st_uid == 0 && !(st.st_mode & (S_IWGRP | S_IWOTH));
}

static int same_owner(pid_t pid) {
    char path[64], line[256];
    snprintf(path, sizeof(path), "/proc/%ld/status", (long)pid);
    FILE *file = fopen(path, "re");
    if (!file) return 0;
    unsigned long real, effective, saved, fs;
    int matches = 0;
    while (fgets(line, sizeof(line), file)) {
        if (sscanf(line, "Uid: %lu %lu %lu %lu", &real, &effective, &saved, &fs) == 4) {
            unsigned long uid = (unsigned long)getuid();
            matches = uid != 0 && uid == (unsigned long)geteuid() &&
                      real == uid && effective == uid && saved == uid && fs == uid;
            break;
        }
    }
    fclose(file);
    return matches;
}

static int valid_sync_pipe(void) {
    struct stat st;
    int flags = fcntl(SYNC_FD, F_GETFL);
    return flags >= 0 && (flags & O_ACCMODE) == O_WRONLY &&
           fstat(SYNC_FD, &st) == 0 && S_ISFIFO(st.st_mode);
}

static int parent_pipe_matches(pid_t parent) {
    char own[128], other[128], path[128], directory[64];
    ssize_t n = readlink("/proc/self/fd/3", own, sizeof(own) - 1);
    if (n < 0) return 0;
    own[n] = '\0';
    if (strncmp(own, "pipe:[", 6)) return 0;
    snprintf(directory, sizeof(directory), "/proc/%ld/fd", (long)parent);
    DIR *fds = opendir(directory);
    if (!fds) return 0;
    int matches = 0;
    struct dirent *entry;
    while ((entry = readdir(fds)) != NULL) {
        char *end = NULL;
        long fd = strtol(entry->d_name, &end, 10);
        if (!end || *end || fd < 0 || fd > INT_MAX) continue;
        snprintf(path, sizeof(path), "/proc/%ld/fd/%ld", (long)parent, fd);
        n = readlink(path, other, sizeof(other) - 1);
        if (n < 0) continue;
        other[n] = '\0';
        if (strcmp(own, other)) continue;
        snprintf(path, sizeof(path), "/proc/%ld/fdinfo/%ld", (long)parent, fd);
        FILE *info = fopen(path, "re");
        if (!info) continue;
        char line[128];
        unsigned int flags;
        while (fgets(line, sizeof(line), info)) {
            if (sscanf(line, "flags: %o", &flags) == 1) {
                matches = (flags & O_ACCMODE) == O_RDONLY;
                break;
            }
        }
        fclose(info);
        if (matches) break;
    }
    closedir(fds);
    return matches;
}

static int close_unused(void) {
#ifdef SYS_close_range
    if (syscall(SYS_close_range, 3U, UINT_MAX, 0U) == 0) return 1;
#endif
    DIR *fds = opendir("/proc/self/fd");
    if (!fds) return 0;
    int scan = dirfd(fds);
    for (;;) {
        errno = 0;
        struct dirent *entry = readdir(fds);
        if (!entry) {
            int ok = errno == 0;
            return closedir(fds) == 0 && ok;
        }
        char *end = NULL;
        long fd = strtol(entry->d_name, &end, 10);
        if (!end || *end || fd < 3 || fd > INT_MAX || fd == scan) continue;
        close((int)fd);
    }
}

static int wait_for_parent(int pidfd) {
    struct timespec start, now;
    if (clock_gettime(CLOCK_MONOTONIC, &start) != 0) return 0;
    struct pollfd fd = { .fd = pidfd, .events = POLLIN };
    int remaining = WAIT_MS;
    for (;;) {
        int n = poll(&fd, 1, remaining);
        if (n > 0) return !!(fd.revents & POLLIN);
        if (n == 0 || errno != EINTR) return 0;
        if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return 0;
        long elapsed = (now.tv_sec - start.tv_sec) * 1000L +
                       (now.tv_nsec - start.tv_nsec) / 1000000L;
        if (elapsed >= WAIT_MS) return 0;
        remaining = WAIT_MS - (int)elapsed;
    }
}

static int run_native(int relaunch) {
    if (!trusted_installed_path(NATIVE)) return fail("native executable missing or unsafe");
    if (relaunch) {
        if (getpgrp() != getpid() && setpgid(0, 0)) return fail("cannot detach restart");
        int nullfd = open("/dev/null", O_RDWR | O_CLOEXEC | O_NOFOLLOW);
        if (nullfd < 0 || dup2(nullfd, STDIN_FILENO) < 0 ||
            dup2(nullfd, STDOUT_FILENO) < 0 || dup2(nullfd, STDERR_FILENO) < 0)
            return fail("cannot redirect restart streams");
        if (nullfd > STDERR_FILENO) close(nullfd);
    }
    if (!close_unused()) return fail("cannot close inherited descriptors");
    execl(NATIVE, NATIVE, (char *)NULL);
    return fail("cannot start native executable");
}

int main(int argc, char **argv) {
    if (getuid() == 0 || getuid() != geteuid() ||
        !link_is("/proc/self/exe", HELPER) ||
        !trusted_installed_path(HELPER) || strcmp(argv[0], OLD) != 0)
        return fail("unexpected helper path");

    /* Only the legacy entry's ordinary no-option launch is supported; the
     * native /usr/bin command remains the normal argument-aware entry. */
    if (argc == 1) return run_native(0);

    if (argc < 5 || strcmp(argv[1], "--type=relauncher") ||
        strcmp(argv[2], "--no-sandbox") || strcmp(argv[3], "---") ||
        strcmp(argv[4], OLD))
        return fail("unexpected Electron restart arguments");
    if (!valid_sync_pipe()) return fail("restart acknowledgement pipe unavailable");

    pid_t parent = getppid();
    if (parent <= 1 || !same_owner(parent)) return fail("unexpected parent uid");
    char parent_exe[64];
    snprintf(parent_exe, sizeof(parent_exe), "/proc/%ld/exe", (long)parent);
    if (!link_is(parent_exe, OLD " (deleted)") || !trusted_executable(parent_exe))
        return fail("unexpected original executable");
    if (!parent_pipe_matches(parent)) return fail("acknowledgement pipe is not owned by the original parent");

    /* Pin the parent process identity before acknowledging. Unlike a PID
     * polling loop, pidfd cannot accidentally wait on a reused process ID. */
    int pidfd = (int)syscall(SYS_pidfd_open, parent, 0);
    if (pidfd < 0 || getppid() != parent) {
        if (pidfd >= 0) close(pidfd);
        return fail("unable to monitor the original process");
    }
    ssize_t n;
    const char ack = '\0';
    do { n = write(SYNC_FD, &ack, 1); } while (n < 0 && errno == EINTR);
    close(SYNC_FD);
    if (n != 1) {
        close(pidfd);
        return fail("restart acknowledgement failed");
    }
    int closed = wait_for_parent(pidfd);
    close(pidfd);
    if (!closed) return fail("original process did not finish exiting");
    return run_native(1);
}
