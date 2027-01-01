#ifndef SURFACE_SHARE_IMPORT_H
#define SURFACE_SHARE_IMPORT_H

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static inline uint64_t surface_share_now(void) {
    struct timespec value;
    if (clock_gettime(CLOCK_MONOTONIC, &value)) return 0;
    return (uint64_t)value.tv_sec * UINT64_C(1000000000) + (uint64_t)value.tv_nsec;
}

static inline uint64_t surface_share_remaining(uint64_t deadline) {
    uint64_t now = surface_share_now();
    return now && now < deadline ? deadline - now : 0;
}

// Only the main actor creates entries in the staging directory. A late
// provider can only write to an already open (possibly unlinked) descriptor.
static inline int surface_share_open(const char *target) {
    if (!target) return -1;
    return open(target, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
}

// Consumes the output descriptor. Read from the provider's descriptor
// only while its file representation is valid. The caller owns cleanup.
static inline int surface_share_copy(const char *source, int out, int limit, uint64_t deadline) {
    if (out < 0) return -1;
    int in = -1, count = 0, result = -1;
    struct stat info;
    if (!source || limit < 0 || limit > 32 * 1024 * 1024 || !surface_share_remaining(deadline)) goto done;
    in = open(source, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    if (in == -1) goto done;
    if (fstat(in, &info) || !S_ISREG(info.st_mode) || info.st_size < 0 || info.st_size > limit) goto done;
    char buffer[32768];
    for (;;) {
        if (!surface_share_remaining(deadline)) goto done;
        ssize_t n = read(in, buffer, sizeof(buffer));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 || n > info.st_size - count) goto done;
        if (!n) break;
        for (ssize_t offset = 0; offset < n;) {
            if (!surface_share_remaining(deadline)) goto done;
            ssize_t sent = write(out, buffer + offset, (size_t)(n - offset));
            if (sent < 0 && errno == EINTR) continue;
            if (sent <= 0) goto done;
            offset += sent;
        }
        count += (int)n;
    }
    if (count == info.st_size && surface_share_remaining(deadline)) result = count;
done:
    if (in >= 0) close(in);
    if (close(out) != 0) result = -1;
    return result;
}

// Concurrent extensions can stage independently. Only the capacity check
// and same-directory rename must be serialized. An app removing a published
// entry can only make more room. Never wait for a suspended extension.
static inline int surface_share_publish(const char *inbox, const char *id, uint64_t deadline) {
    if (!inbox || !id || strlen(id) != 32 || strspn(id, "0123456789abcdef") != 32) return EINVAL;
    if (!surface_share_remaining(deadline)) return ETIMEDOUT;
    int fd = open(inbox, O_DIRECTORY | O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return errno;
    DIR *listing = fdopendir(fd);
    if (!listing) { int reason = errno; close(fd); return reason; }
    int result = 0;
    int lock = openat(fd, ".publish.lock", O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK, 0600);
    struct stat info;
    if (lock < 0 || fstat(lock, &info) || !S_ISREG(info.st_mode) || info.st_nlink != 1) {
        result = EIO;
        goto done;
    }
    if (flock(lock, LOCK_EX | LOCK_NB)) { result = errno; goto done; }
    unsigned count = 0;
    for (;;) {
        errno = 0;
        struct dirent *entry = readdir(listing);
        if (!entry) { if (errno) { result = errno; goto done; } break; }
        if (entry->d_name[0] == '.') continue;
        if (!strcmp(entry->d_name, id)) { result = EEXIST; goto done; }
        if (++count >= 8) { result = ENOSPC; goto done; }
    }
    char hidden[34] = ".";
    memcpy(hidden + 1, id, 33);
    if (fstatat(fd, hidden, &info, AT_SYMLINK_NOFOLLOW) || !S_ISDIR(info.st_mode)) {
        result = EINVAL;
        goto done;
    }
    // The main actor's timer cannot run during synchronous I/O. Check
    // elapsed time inside the publication lock, just before committing.
    if (!surface_share_remaining(deadline)) result = ETIMEDOUT;
    else if (renameat(fd, hidden, fd, id)) result = errno;
done:
    if (lock >= 0) close(lock);
    closedir(listing);
    return result;
}
#endif
