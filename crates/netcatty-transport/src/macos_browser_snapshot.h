// One main-thread snapshot slot per WKWebView owner. In particular, no page
// pixels belong to the shared site-data session or the download history.
@interface NetcattyPageSnapshot : NSObject
@property(nonatomic) NSUInteger generation;
@property(nonatomic, strong) NSData *png;
@property(nonatomic, strong) NSURL *url;
@end

@implementation NetcattyPageSnapshot
- (void)clear {
    self.generation++;
    self.png = nil;
    self.url = nil;
}

- (BOOL)capture:(WKWebView *)view {
    if (!view || view.hidden || !view.superview || !netcatty_browser_allows_navigation(view.URL)) return NO;
    [self clear];
    NSRect bounds = view.bounds;
    CGFloat w = bounds.size.width, h = bounds.size.height;
    if (!isfinite(w) || !isfinite(h) || w < 1 || h < 1) return NO;
    // Keep the native display scale for ordinary panes. Limit very large
    // canvases to 4096 pixels per dimension and approximately 8 megapixels.
    CGFloat scale = MAX(1, view.window.backingScaleFactor);
    CGFloat limit = MIN(4096.0 / MAX(w,h), sqrt(8388608.0 / (w*h)));
    WKSnapshotConfiguration *config = [WKSnapshotConfiguration new];
    config.rect = bounds;
    config.snapshotWidth = @(MAX(1, floor(w * MIN(1, limit / scale))));
    config.afterScreenUpdates = NO;
    self.url = view.URL;
    NSUInteger generation = self.generation;
    __weak typeof(self) weakSlot = self;
    __weak WKWebView *weakPage = view;
    [view takeSnapshotWithConfiguration:config completionHandler:^(NSImage *image, NSError *error) {
        NetcattyPageSnapshot *slot = weakSlot;
        if (!slot || slot.generation != generation || !weakPage.hidden ||
            ![slot.url isEqual:weakPage.URL] || error || !image) return;
        CGImageRef cg = [image CGImageForProposedRect:NULL context:nil hints:nil];
        if (!cg || CGImageGetWidth(cg) > 4096 || CGImageGetHeight(cg) > 4096) return;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:cg];
        // Compression must never block dismissal of the overlay.
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            @autoreleasepool {
                NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                if (!png.length || png.length > 40 * 1024 * 1024) return;
                dispatch_async(dispatch_get_main_queue(), ^{
                    NetcattyPageSnapshot *current = weakSlot;
                    if (current.generation == generation && weakPage.hidden &&
                        [current.url isEqual:weakPage.URL]) current.png = png;
                });
            }
        });
    }];
    return YES;
}

- (uint8_t *)takePNG:(WKWebView *)view length:(size_t *)length {
    if (!self.png.length) return NULL;
    NSData *png = view.hidden && [view.URL isEqual:self.url] ? self.png : nil;
    [self clear];
    if (!png) return NULL;
    uint8_t *bytes = malloc(png.length);
    if (bytes) {
        memcpy(bytes, png.bytes, png.length);
        *length = png.length;
    }
    return bytes;
}
@end
