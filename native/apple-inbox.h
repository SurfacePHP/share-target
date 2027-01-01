#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static BOOL validID(NSString *key) {
    return [key isKindOfClass:NSString.class] && key.length == 32 &&
        [key rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"].invertedSet].location == NSNotFound;
}

static int directory(int parent, const char *name) {
    return openat(parent, name, O_RDONLY | O_CLOEXEC | O_DIRECTORY | O_NOFOLLOW);
}

// Only names published by the extension are candidates. Ignore its hidden
// staging directories and break timestamp ties deterministically.
static NSString *oldest(int inbox, NSString **error) {
    int fd = dup(inbox);
    DIR *stream = fd < 0 ? NULL : fdopendir(fd);
    if (!stream) {
        if (fd >= 0) close(fd);
        *error = @"inbox_unavailable";
        return nil;
    }
    NSString *first = nil;
    struct timespec earliest = {0};
    @try {
        for (;;) {
            errno = 0;
            struct dirent *item = readdir(stream);
            if (!item) {
                if (errno) *error = @"inbox_unavailable";
                return first;
            }
            if (strlen(item->d_name) != 32) continue;
            NSString *key = [NSString stringWithUTF8String:item->d_name];
            if (!validID(key)) continue;
            struct stat st;
            if (fstatat(inbox, item->d_name, &st, AT_SYMLINK_NOFOLLOW)) {
                if (errno == ENOENT) continue;
                *error = @"inbox_unavailable";
                return nil;
            }
#ifdef __APPLE__
            struct timespec date = st.st_birthtimespec;
#else
            struct timespec date = st.st_mtim;
#endif
            if (!first || date.tv_sec < earliest.tv_sec ||
                (date.tv_sec == earliest.tv_sec && (date.tv_nsec < earliest.tv_nsec ||
                 (date.tv_nsec == earliest.tv_nsec && [key compare:first] == NSOrderedAscending)))) {
                first = key;
                earliest = date;
            }
        }
    } @finally {
        closedir(stream);
    }
}

static NSDictionary *manifest(int dir) {
    int fd = openat(dir, "share.json", O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0) return nil;
    @try {
        struct stat st;
        if (fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_nlink != 1 ||
            st.st_size < 1 || st.st_size > 512 * 1024) return nil;
        NSUInteger length = (NSUInteger)st.st_size;
        NSMutableData *data = [NSMutableData dataWithLength:length];
        for (NSUInteger n = 0; n < length;) {
            ssize_t count = read(fd, (char *)data.mutableBytes + n, length - n);
            if (count < 0 && errno == EINTR) continue;
            if (count <= 0) return nil;
            n += count;
        }
        char extra;
        if (read(fd, &extra, 1) != 0) return nil;
        id json = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        return [json isKindOfClass:NSDictionary.class] ? json : nil;
    } @finally {
        close(fd);
    }
}

static NSDictionary *readShare(int dir, NSString *base, NSString *key, NSString **error) {
    NSDictionary *share = manifest(dir);
    NSArray *files = share[@"files"];
    id message = share[@"text"];
    if (![files isKindOfClass:NSArray.class] || files.count > 8 ||
        (message == NSNull.null ? files.count == 0 :
         (![message isKindOfClass:NSString.class] || [message length] > 65536))) return nil;
    NSMutableArray *result = [NSMutableArray array];
    int64_t remaining = 32 * 1024 * 1024;
    *error = [@"invalid_file:" stringByAppendingString:key];
    for (NSDictionary *file in files) {
        if (![file isKindOfClass:NSDictionary.class]) return nil;
        NSString *name = [NSString stringWithFormat:@"%lu.bin", (unsigned long)result.count];
        NSNumber *bytes = file[@"bytes"];
        id mime = file[@"mime"] ?: NSNull.null;
        if (![name isEqual:file[@"name"]] || ![bytes isKindOfClass:NSNumber.class] ||
            CFGetTypeID((__bridge CFTypeRef)bytes) == CFBooleanGetTypeID() ||
            (mime != NSNull.null && (![mime isKindOfClass:NSString.class] || [mime length] > 255 ||
             [mime rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound))) return nil;
        struct stat st;
        if (fstatat(dir, name.UTF8String, &st, AT_SYMLINK_NOFOLLOW) || !S_ISREG(st.st_mode) ||
            st.st_nlink != 1 || st.st_size < 0 || st.st_size > remaining || bytes.doubleValue != st.st_size) return nil;
        remaining -= st.st_size;
        [result addObject:@{@"path":[base stringByAppendingPathComponent:name], @"bytes":@(st.st_size), @"mime":mime}];
    }
    *error = nil;
    return @{@"id":key, @"text":message, @"files":result};
}

static BOOL removeShare(int inbox, NSString *key) {
    const char *name = key.UTF8String;
    int dir = directory(inbox, name);
    if (dir < 0) {
        if (errno == ENOENT) return YES;
        // Removing a damaged link must never traverse its destination.
        struct stat st;
        return !fstatat(inbox, name, &st, AT_SYMLINK_NOFOLLOW) && !S_ISDIR(st.st_mode) &&
               !unlinkat(inbox, name, 0);
    }
    @try {
        for (int index = 0; index < 8; ++index) {
            NSString *part = [NSString stringWithFormat:@"%d.bin", index];
            if (unlinkat(dir, part.UTF8String, 0) && errno != ENOENT) return NO;
        }
        if (unlinkat(dir, "share.json", 0) && errno != ENOENT) return NO;
        return !unlinkat(inbox, name, AT_REMOVEDIR) || errno == ENOENT;
    } @finally {
        close(dir);
    }
}

static id inspectInbox(NSString *group, NSString *removeID, SurfaceInboxJob *job, NSString **error) {
    NSURL *root = [NSFileManager.defaultManager containerURLForSecurityApplicationGroupIdentifier:group];
    if (!root.isFileURL || !root.path.isAbsolutePath) { *error = @"missing_app_group"; return nil; }
    NSString *base = [root.path stringByAppendingPathComponent:@"SurfaceInbox"];
    int inbox = directory(AT_FDCWD, base.fileSystemRepresentation);
    if (inbox < 0) {
        if (errno == ENOENT) return removeID ? (id)@YES : NSNull.null;
        *error = @"inbox_unavailable";
        return nil;
    }
    @try {
        if (job.closed) return nil;
        if (removeID) return @(removeShare(inbox, removeID));
        NSString *key = oldest(inbox, error);
        if (*error || !key) return NSNull.null;
        *error = [@"invalid_share:" stringByAppendingString:key];
        int dir = directory(inbox, key.UTF8String);
        if (dir < 0) return nil;
        @try {
            return readShare(dir, [base stringByAppendingPathComponent:key], key, error);
        } @finally {
            close(dir);
        }
    } @finally {
        close(inbox);
    }
}

static void inboxRequest(NSString *op, NSDictionary *args, SurfaceCompletion done) {
    NSString *group = [NSBundle.mainBundle objectForInfoDictionaryKey:@"SurfaceShareGroup"];
    if (![group isKindOfClass:NSString.class] || !group.length) { done(nil, @"missing_app_group"); return; }
    BOOL remove = [op isEqual:@"remove"];
    if (!remove && ![op isEqual:@"peek"]) { done(nil, @"unknown_operation"); return; }
    NSString *key = remove ? args[@"id"] : nil;
    if (remove && !validID(key)) { done(nil, @"invalid_id"); return; }
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("dev.surfacephp.inbox", DISPATCH_QUEUE_SERIAL); });
    __weak SurfaceInboxJob *owner = [SurfaceInboxJob begin:done seconds:30 timeout:@"inbox_timeout"];
    dispatch_async(queue, ^{
        @autoreleasepool {
            SurfaceInboxJob *task = owner;
            if (!task || task.closed) return;
            NSString *error = nil;
            id value = nil;
            @try { value = inspectInbox(group, key, task, &error); }
            @catch (NSException *exception) { error = @"inbox_unavailable"; }
            task.callback(value, error);
        }
    });
}
