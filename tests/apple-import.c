#define _POSIX_C_SOURCE 200809L
#include <assert.h>
#include <stdio.h>
#include <errno.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static int interrupts, failWrite, shortInput;
static int nextTick, clockFailure;
static int tick(clockid_t clock, struct timespec *value) {
    assert(clock == CLOCK_MONOTONIC);
    if (clockFailure) return -1;
    *value = (struct timespec){0, ++nextTick};
    return 0;
}
static ssize_t read_chunk(int fd, void *buffer, size_t size) {
    if (interrupts == 2) { --interrupts; errno = EINTR; return -1; }
    if (shortInput && lseek(fd, 0, SEEK_CUR) > 0) return 0;
    return read(fd, buffer, size > 97 ? 97 : size);
}
static ssize_t write_chunk(int fd, const void *buffer, size_t size) {
    if (interrupts == 1) { --interrupts; errno = EINTR; return -1; }
    if (failWrite && lseek(fd, 0, SEEK_CUR) > 0) { errno = ENOSPC; return -1; }
    return write(fd, buffer, size > 67 ? 67 : size);
}
#define read read_chunk
#define write write_chunk
#define clock_gettime tick
#include "../native/share-import.h"
#undef clock_gettime
#undef read
#undef write

static int copy_and_clean(const char *source, const char *target, int limit, uint64_t deadline) {
    int fd = surface_share_open(target);
    if (fd < 0) return -1;
    int result = surface_share_copy(source, fd, limit, deadline);
    assert(fcntl(fd, F_GETFD) == -1 && errno == EBADF);
    if (result < 0) assert(!unlink(target));
    return result;
}

int main(void) {
    const unsigned bytes = 65537;
    FILE *file = fopen("input", "wb");
    assert(file);
    for (unsigned i = 0; i < bytes; ++i) assert(fputc(i % 251, file) != EOF);
    assert(!fclose(file));
    assert(!symlink("input", "link"));
    assert(!mkfifo("fifo", 0600));
    const uint64_t limit = UINT64_MAX;
    clockFailure = 1;
    assert(!surface_share_remaining(limit));
    assert(copy_and_clean("input", "output", bytes, limit) == -1);
    clockFailure = 0;
    assert(copy_and_clean("link", "output", bytes, limit) == -1);
    assert(copy_and_clean("fifo", "output", bytes, limit) == -1);
    assert(copy_and_clean(".", "output", bytes, limit) == -1);
    assert(copy_and_clean("input", "output", bytes - 1, limit) == -1);
    assert(copy_and_clean("input", "input", bytes, limit) == -1);
    assert(copy_and_clean("input", "output", bytes, nextTick + 5) == -1 && access("output", F_OK));
    // Cancel after handing the destination to a delayed provider. An open
    // descriptor must not prevent cleanup or allow it to recreate the file.
    assert(!mkdir("pending", 0700));
    int late = surface_share_open("pending/0.bin");
    assert(late >= 0 && !unlink("pending/0.bin") && !rmdir("pending"));
    assert(surface_share_copy("input", late, bytes, limit) == (int)bytes);
    assert(fcntl(late, F_GETFD) == -1 && errno == EBADF && access("pending", F_OK));
    failWrite = 1;
    assert(copy_and_clean("input", "output", bytes, limit) == -1 && access("output", F_OK) == -1);
    failWrite = 0;
    shortInput = 1;
    assert(copy_and_clean("input", "output", bytes, limit) == -1 && access("output", F_OK) == -1);
    shortInput = 0;
    interrupts = 2;
    assert(copy_and_clean("input", "output", bytes, limit) == (int)bytes && !interrupts);
    file = fopen("output", "rb");
    assert(file);
    for (unsigned i = 0; i < bytes; ++i) assert(fgetc(file) == (int)(i % 251));
    assert(fgetc(file) == EOF && !ferror(file));
    assert(!fclose(file));
    assert(!mkdir("inbox", 0700));
    assert(!symlink("inbox", "redirect"));
    assert(!chdir("inbox"));
    int lock = open(".publish.lock", O_CREAT | O_RDWR, 0600);
    assert(lock >= 0 && !flock(lock, LOCK_EX));
    assert(surface_share_publish(".", "../invalid", limit) == EINVAL);
    for (unsigned n = 0; n < 9; ++n) {
        char temp[34];
        snprintf(temp, sizeof temp, ".%032x", n);
        char *id = temp + 1;
        assert(!mkdir(temp, 0700));
        if (!n) {
            assert(surface_share_publish(".", id, limit) == EWOULDBLOCK && !access(temp, F_OK));
            assert(surface_share_publish("../redirect", id, limit) != 0);
            assert(!close(lock));
            assert(surface_share_publish(".", id, nextTick) == ETIMEDOUT);
            assert(surface_share_publish(".", id, nextTick + 2) == ETIMEDOUT);
            assert(!access(temp, F_OK) && access(id, F_OK));
        }
        if (n < 8) {
            assert(!surface_share_publish(".", id, limit) && !access(id, F_OK) && access(temp, F_OK));
            assert(surface_share_publish(".", id, limit) == EEXIST);
        } else {
            assert(surface_share_publish(".", id, limit) == ENOSPC && !access(temp, F_OK) && access(id, F_OK));
            assert(!rmdir("00000000000000000000000000000000"));
            assert(!surface_share_publish(".", id, limit));
        }
    }
    puts("PASS: fragmented I/O, EINTR, EOF, links, size, cancellation, late copy, deadlines, lock and queue cap");
}
