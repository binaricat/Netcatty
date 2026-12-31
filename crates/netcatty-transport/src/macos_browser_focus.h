// The embedded WKWebView is a direct child of the GPUI host. AppKit also
// asks sibling and hidden views about key equivalents; only the page which
// actually owns keyboard input may translate a browser shortcut.
static BOOL netcatty_page_has_focus(WKWebView *view) {
    NSResponder *responder = view.window.firstResponder;
    return responder && (responder == view ||
        ([responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:view]));
}

static void netcatty_return_focus(WKWebView *view) {
    if (view.superview && netcatty_page_has_focus(view))
        [view.window makeFirstResponder:view.superview];
}

static BOOL netcatty_focus_page(WKWebView *view, NSView *host) {
    if (!host || view.superview != host || !host.window || view.hiddenOrHasHiddenAncestor ||
        NSIsEmptyRect(view.bounds)) return NO;
    if (!netcatty_page_has_focus(view)) [host.window makeFirstResponder:view];
    return netcatty_page_has_focus(view);
}

@interface NetcattyBrowserPage : WKWebView
@property(nonatomic, copy) void (^sendShortcut)(NSString *);
@property(nonatomic, strong) id hostClickMonitor;
@end
@implementation NetcattyBrowserPage
- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    if (self.hostClickMonitor) {
        [NSEvent removeMonitor:self.hostClickMonitor];
        self.hostClickMonitor = nil;
    }
    if (!self.window) return;
    // GPUI changes pane focus internally. Return AppKit keyboard ownership before
    // the host handles a click, without intercepting clicks inside WebKit.
    __weak NetcattyBrowserPage *weakPage = self;
    __block BOOL trackingHost = NO;
    NSEventMask mask = NSEventMaskLeftMouseDown | NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp;
    self.hostClickMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:mask
        handler:^NSEvent *(NSEvent *event) {
            NetcattyBrowserPage *page = weakPage;
            NSView *host = page.superview;
            if (event.type == NSEventTypeLeftMouseDown) trackingHost = NO;
            if (!host || event.window != page.window) return event;
            if (event.type == NSEventTypeLeftMouseDown) {
                if (!netcatty_page_has_focus(page) ||
                    [event.window.contentView hitTest:event.locationInWindow] != host) return event;
                netcatty_return_focus(page);
                // AppKit can consume the first click when ending web text editing.
                // Keep the entire gesture with the pane that received the down.
                trackingHost = YES;
                [host mouseDown:event];
            } else if (!trackingHost) {
                return event;
            } else if (event.type == NSEventTypeLeftMouseDragged) {
                [host mouseDragged:event];
            } else {
                trackingHost = NO;
                [host mouseUp:event];
            }
            return nil;
        }];
}

- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (self.hiddenOrHasHiddenAncestor || !netcatty_page_has_focus(self) ||
        (event.window && event.window != self.window)) return NO;
    if (event.type == NSEventTypeKeyDown && (event.modifierFlags & NSEventModifierFlagCommand)) {
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if (self.sendShortcut && [@[@"l",@"t",@"w",@"r"] containsObject:key]) {
            // Return input before publishing L/T, without waiting for GPUI's
            // next web-state poll. R/W leave the current page focused.
            if ([key isEqual:@"l"] || [key isEqual:@"t"]) netcatty_return_focus(self);
            self.sendShortcut(key);
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
@end
