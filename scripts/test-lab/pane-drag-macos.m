#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <unistd.h>

static pid_t target;
static CGRect frame;
static BOOL foreground;

static void post(CGEventRef event) {
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front.processIdentifier != target) { NSLog(@"Focus changed: %@", front.bundleIdentifier); exit(3); }
    if (!foreground && (CGEventGetType(event) == kCGEventKeyDown || CGEventGetType(event) == kCGEventKeyUp))
        CGEventPostToPid(target, event);
    else
        CGEventPost(kCGHIDEventTap, event);
    CFRelease(event);
}

static void mouse(CGEventType type, int x, int y) {
    CGPoint p = CGPointMake(frame.origin.x + x, frame.origin.y + y);
    if (type == kCGEventLeftMouseDown) {
        AXUIElementRef system = AXUIElementCreateSystemWide(), hit = NULL;
        pid_t pid = 0;
        AXUIElementCopyElementAtPosition(system, p.x, p.y, &hit);
        if (hit) { AXUIElementGetPid(hit, &pid); CFRelease(hit); }
        CFRelease(system);
        if (pid != target) exit(7);
    }
    CGEventRef event = CGEventCreateMouseEvent(NULL, type, p, kCGMouseButtonLeft);
    CGEventSetIntegerValueField(event, kCGMouseEventClickState, 1);
    post(event);
    usleep(90000);
}

static void key(int code, CGEventFlags flags) {
    for (int down = 1; down >= 0; --down) {
        CGEventRef event = CGEventCreateKeyboardEvent(NULL, code, down);
        CGEventSetFlags(event, flags);
        post(event);
    }
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !CGPreflightPostEventAccess()) return 2;
        if (argc == 1) {
            NSLog(@"Front: %@, idle %.1fs", NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier,
                  CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType));
            if (CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType) < 5) return 8;
            return [NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier isEqualToString:@"com.apple.Terminal"] ? 0 : 3;
        }
        if (argc != 3) return 1;
        target = atoi(argv[1]);
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:target];
        if (![app.executableURL.lastPathComponent isEqualToString:@"netcatty-gpui"] &&
            !([app.executableURL.lastPathComponent isEqualToString:@"Netcatty"] &&
              [[[NSBundle bundleWithURL:app.bundleURL] objectForInfoDictionaryKey:@"NetcattyNativeRuntime"] isEqualToString:@"gpui"])) return 4;
        NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
        for (NSDictionary *w in windows) {
            if ([w[@"kCGWindowOwnerPID"] intValue] != target || [w[@"kCGWindowLayer"] intValue]) continue;
            CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[@"kCGWindowBounds"], &frame);
            break;
        }
        NSLog(@"target %d %@", target, NSStringFromRect(frame));
        if (frame.size.width < 700 || frame.size.height < 500) return 5;
        NSString *action = @(argv[2]);
        if ([action isEqualToString:@"neighbor"]) {
            NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
            if (front.processIdentifier != target) {
                if (![front.bundleIdentifier isEqualToString:@"com.apple.Terminal"]) return 3;
                AXUIElementRef fixture = AXUIElementCreateApplication(target);
                AXError result = AXUIElementSetAttributeValue(fixture, kAXFrontmostAttribute, kCFBooleanTrue);
                CFRelease(fixture);
                if (result != kAXErrorSuccess) { NSLog(@"AX activation: %d", result); return 3; }
                [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.4]];
            }
            mouse(kCGEventMouseMoved, 160, frame.size.height * .72);
            mouse(kCGEventLeftMouseDown, 160, frame.size.height * .72);
            mouse(kCGEventLeftMouseUp, 160, frame.size.height * .72);
            key(11, 0);
        } else if ([@[@"pid-prev", @"pid-next", @"hid-prev", @"hid-next"] containsObject:action]) {
            foreground = [action hasPrefix:@"hid-"];
            BOOL previous = [action hasSuffix:@"prev"];
            key(previous ? 33 : 30, kCGEventFlagMaskCommand | kCGEventFlagMaskShift);
            usleep(300000);
            key(previous ? 6 : 9, 0);
        } else if ([action isEqualToString:@"back"] || [action isEqualToString:@"first"]) {
            BOOL first = [action isEqualToString:@"first"];
            int x = first ? 250 : 375;
            mouse(kCGEventMouseMoved, x, 18);
            mouse(kCGEventLeftMouseDown, x, 18);
            mouse(kCGEventLeftMouseUp, x, 18);
            key(first ? 6 : 9, 0);
        } else {
            BOOL cancel = [action isEqualToString:@"cancel"];
            if (!cancel && ![action isEqualToString:@"detach"]) return 6;
            int x = cancel ? frame.size.width + 30 : 205, y = cancel ? 240 : 18;
            // Start inside the 127.0.0.1 title, not the gap before its copy button.
            mouse(kCGEventMouseMoved, 24, 49);
            mouse(kCGEventLeftMouseDown, 24, 49);
            mouse(kCGEventLeftMouseDragged, 90, 55);
            mouse(kCGEventLeftMouseDragged, x, y);
            mouse(kCGEventLeftMouseUp, x, y);
            key(cancel ? 12 : 6, 0);
        }
    }
}
