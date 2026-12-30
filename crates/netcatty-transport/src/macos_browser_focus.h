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
@end
@implementation NetcattyBrowserPage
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
