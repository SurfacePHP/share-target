#import "SurfaceApplePlugin.h"
#define SurfacePendingOperation SurfaceInboxJob
#include "../apple-operation.h"
#include "../apple-inbox.h"

SURFACE_APPLE_PLUGIN(share_target, ^(NSString *op, NSDictionary *args, SurfaceCompletion done) {
    inboxRequest(op, args, done);
})
