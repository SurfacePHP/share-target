#import <AppKit/AppKit.h>
#define PLUGIN_ID "share_target"
#include "abi.h"
#include "requests.h"
typedef void (^SurfaceCompletion)(id,NSString *);
static void invoke(NSString *,NSDictionary *,SurfaceCompletion);
static NSDictionary *dispatch(NSString *op, NSDictionary *args) {
    return submit(op, args, ^(NSString *token) {
        invoke(op,args,^(id value,NSString *reason) {
            finish_request(token, reason ? failure(reason) : success(value));
        });
    });
}

static BOOL validID(NSString *key) {
    return [key isKindOfClass:NSString.class] && key.length == 32 &&
        [key rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"].invertedSet].location == NSNotFound;
}

static void invoke(NSString *op, NSDictionary *args, SurfaceCompletion done) {
    NSString *group = [NSBundle.mainBundle objectForInfoDictionaryKey:@"SurfaceShareGroup"];
    NSFileManager *fm = NSFileManager.defaultManager;
    NSURL *root = group.length ? [fm containerURLForSecurityApplicationGroupIdentifier:group] : nil;
    if (!root) { done(nil, @"missing_app_group"); return; }
    NSURL *inbox = [root URLByAppendingPathComponent:@"SurfaceInbox"];
    if ([op isEqual:@"remove"]) {
        NSString *key = args[@"id"];
        if (!validID(key)) { done(nil, @"invalid_id"); return; }
        done(@([fm removeItemAtURL:[inbox URLByAppendingPathComponent:key] error:NULL]), nil);
        return;
    }
    if (![op isEqual:@"peek"]) { done(nil, @"unknown_operation"); return; }
    NSError *error = nil;
    NSArray *items = [fm contentsOfDirectoryAtURL:inbox includingPropertiesForKeys:@[NSURLCreationDateKey]
                                        options:NSDirectoryEnumerationSkipsHiddenFiles error:&error];
    if (error && error.code != NSFileReadNoSuchFileError) { done(nil, @"inbox_unavailable"); return; }
    NSURL *first = nil;
    NSDate *earliest = nil;
    for (NSURL *item in items) {
        if (!validID(item.lastPathComponent)) continue;
        NSDate *date = nil;
        [item getResourceValue:&date forKey:NSURLCreationDateKey error:NULL];
        if (!first || [date compare:earliest] == NSOrderedAscending) { first = item; earliest = date; }
    }
    if (!first) { done(NSNull.null, nil); return; }
    NSData *data = [NSData dataWithContentsOfURL:[first URLByAppendingPathComponent:@"share.json"]];
    NSMutableDictionary *share = data ? [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingMutableContainers error:NULL] : nil;
    if (![share isKindOfClass:NSDictionary.class] || ![share[@"files"] isKindOfClass:NSArray.class]) {
        done(nil, @"invalid_share"); return;
    }
    share[@"id"] = first.lastPathComponent;
    NSUInteger index = 0;
    for (NSMutableDictionary *file in share[@"files"]) {
        NSString *name = [NSString stringWithFormat:@"%lu.bin", (unsigned long)index++];
        if (![file isKindOfClass:NSDictionary.class] || ![name isEqual:file[@"name"]]) { done(nil, @"invalid_file"); return; }
        file[@"path"] = [first URLByAppendingPathComponent:name].path;
        [file removeObjectForKey:@"name"];
    }
    done(share, nil);
}
