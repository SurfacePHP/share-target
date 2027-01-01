#import <AppKit/AppKit.h>
#define PLUGIN_ID "share_target"
#include "abi.h"
#include "requests.h"
typedef void (^SurfaceCompletion)(id, NSString *);
#define SurfacePendingOperation SurfaceInboxJob
#include "../apple-operation.h"
#include "../apple-inbox.h"

__attribute__((visibility("default"))) void surface_plugin_shutdown(void) {
    if (NSThread.isMainThread) [SurfaceInboxJob stopAll:nil];
    else dispatch_async(dispatch_get_main_queue(), ^{ [SurfaceInboxJob stopAll:nil]; });
}

static NSDictionary *dispatch(NSString *op, NSDictionary *args) {
    return submit(op, args, ^(NSString *token) {
        inboxRequest(op, args, ^(id value, NSString *reason) {
            finish_request(token, reason ? failure(reason) : success(value));
        });
    });
}
