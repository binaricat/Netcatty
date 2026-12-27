// Test process only. Deliver literal key events directly to this Electron
// window, never to the system event queue or an arbitrary responder.
#import <AppKit/AppKit.h>
#include <node_api.h>

static napi_value send_test_key(napi_env env, napi_callback_info info) {
    size_t count = 2;
    napi_value args[2];
    uint32_t number, code;
    if (napi_get_cb_info(env, info, &count, args, NULL, NULL) != napi_ok ||
        count != 2 || napi_get_value_uint32(env, args[0], &number) != napi_ok ||
        napi_get_value_uint32(env, args[1], &code) != napi_ok ||
        ![NSThread isMainThread]) {
        napi_throw_error(env, NULL, "Expected window number and key code on main thread");
        return NULL;
    }
    NSWindow *window = NSApp.keyWindow;
    if (!window || window.windowNumber != number ||
        ![window.firstResponder isKindOfClass:NSView.class] ||
        ![((NSView *)window.firstResponder).inputContext.selectedKeyboardInputSource
            isEqualToString:@"com.apple.inputmethod.SCIM.ITABC"]) {
        napi_throw_error(env, NULL, "Expected focused test window with Simplified Chinese Pinyin");
        return NULL;
    }
    if (code == 0) {
        // Only inspect this harness's own candidate panel geometry.
        // Neither titles nor candidate text are queried.
        napi_value panels;
        napi_create_array(env, &panels);
        uint32_t i = 0;
        for (NSWindow *panel in NSApp.windows) {
            if (!panel.isVisible || panel.level <= window.level ||
                panel.frame.size.width < 60 || panel.frame.size.height < 12) continue;
            napi_value y;
            napi_create_double(env, panel.frame.origin.y, &y);
            napi_set_element(env, panels, i++, y);
        }
        return panels;
    }
    switch (code) {
        case 6: case 4: case 31: case 45: case 5: // zhong
        case 13: case 14: case 37: case 34: // wen, lin
        case 36: case 49: case 53: // Return, Space, Escape
            break;
        default:
            napi_throw_error(env, NULL, "Unexpected test key");
            return NULL;
    }
    for (int down = 1; down >= 0; --down) {
        CGEventRef press = CGEventCreateKeyboardEvent(NULL, code, down);
        if (!press) {
            napi_throw_error(env, NULL, "Could not create test event");
            return NULL;
        }
        NSEvent *event = [NSEvent eventWithCGEvent:press];
        CFRelease(press);
        if (!event || !window.isKeyWindow) {
            napi_throw_error(env, NULL, "Test window lost focus");
            return NULL;
        }
        [window sendEvent:event];
    }
    napi_value result;
    napi_get_undefined(env, &result);
    return result;
}

NAPI_MODULE_INIT() {
    napi_value f;
    napi_create_function(env, "send", NAPI_AUTO_LENGTH, send_test_key, NULL, &f);
    return f;
}
