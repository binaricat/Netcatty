// Native macOS WKWebView host browser bridge for Netcatty GPUI.
// Attaches a real WKWebView subview onto the active GPUI NSWindow.contentView,
// routes traffic through the host's live SSH -D SOCKS5 proxy on macOS 14+ via
// Network.framework `nw_proxy_config_create_socksv5`, and syncs frame geometry
// & navigation state safely on the main queue.

#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#import <Network/Network.h>
#include <arpa/inet.h>
#import <WebKit/WebKit.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    char *url;
    char *title;
    char *last_error;
    bool is_loading;
    bool can_go_back;
    bool can_go_forward;
    double estimated_progress;
    char *favicon_data_url;
} NetcattyWebViewStateC;

static inline void netcatty_run_on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_async(dispatch_get_main_queue(), block);
    }
}

static char *netcatty_strdup(NSString *str) {
    if (str == nil) {
        return NULL;
    }
    const char *utf8 = [str UTF8String];
    if (utf8 == NULL) {
        return NULL;
    }
    return strdup(utf8);
}

static BOOL netcatty_browser_allows_navigation(NSURL *url) {
    NSString *scheme = url.scheme.lowercaseString;
    return ([scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"]) &&
           url.host.length > 0 && url.user.length == 0 && url.password.length == 0;
}

// A terminal browser shares transient site data only among its own page views.
// WebKit can send a literal loopback host to this Mac even with a configured SOCKS route.
// For remote HTTP pages use a reserved DNS name decoded by the browser-owned SSH listener.
static NSString *const netcattyRouteSuffix = @".netcatty-ssh.invalid";

static NSString *netcatty_loopback_name(NSString *host) {
    NSString *value=[host.lowercaseString stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"[]."]];
    if ([value isEqualToString:@"localhost"] || [value hasSuffix:@".localhost"]) return value;
    struct in_addr ipv4;
    if (value && inet_pton(AF_INET,value.UTF8String,&ipv4)==1 && (ntohl(ipv4.s_addr)>>24)==127) return value;
    struct in6_addr ipv6;
    if (value && inet_pton(AF_INET6,value.UTF8String,&ipv6)==1 && IN6_IS_ADDR_LOOPBACK(&ipv6)) return @"ipv6-loopback";
    return nil;
}

static NSURL *netcatty_logical_url(NSURL *url) {
    if (![url.host.lowercaseString hasSuffix:netcattyRouteSuffix]) return url;
    NSURLComponents *parts=[NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO];
    NSString *original=[parts.host substringToIndex:parts.host.length-netcattyRouteSuffix.length];
    parts.host=[original isEqualToString:@"ipv6-loopback"]?@"[::1]":original;
    return parts.URL;
}

static void netcatty_configure_page_route(WKWebsiteDataStore *store, NSString *host, uint16_t port) {
    if (@available(macOS 14.0, *)) {
        if (host.length == 0 || port == 0) { store.proxyConfigurations = @[]; return; }
        char service[16];
        snprintf(service, sizeof(service), "%u", (unsigned)port);
        nw_endpoint_t endpoint=nw_endpoint_create_host(host.UTF8String, service);
        nw_proxy_config_t proxy=nw_proxy_config_create_socksv5(endpoint);
        nw_proxy_config_set_failover_allowed(proxy,false);
        store.proxyConfigurations=@[proxy];
    }
}

#import "macos_browser_downloads.h"
#import "macos_browser_snapshot.h"

@interface NetcattyBrowserSession : NSObject
@property(nonatomic, strong) WKWebsiteDataStore *store;
@end
@implementation NetcattyBrowserSession
@end

#import "macos_browser_focus.h"

// NSURL may preserve an explicit default port. Compare normalized origins,
// including scheme and effective port, rather than matching host substrings.
static NSArray *netcatty_icon_origin(NSURL *url) {
    if (!netcatty_browser_allows_navigation(url)) return nil;
    NSString *scheme = url.scheme.lowercaseString;
    return @[scheme, url.host.lowercaseString, url.port ?: ([scheme isEqual:@"https"] ? @443 : @80)];
}

static NSString *const netcattyIconScript =
    @"// This code runs in WKContentWorld.defaultClientWorld, never the page JS realm.\n"
    @"const links = () => {\n"
    @"    const out = new Set();\n"
    @"    for (const el of document.querySelectorAll('head link[rel~=\"icon\" i][href]')) {\n"
    @"        if (out.size >= 6) break;\n"
    @"        if (el.href.length <= 92000) out.add(el.href);\n"
    @"    }\n"
    @"    return [...out];\n"
    @"};\n"
    @"const candidates = links();\n"
    @"if (!globalThis.netcattyIcons && document.head) {\n"
    @"    let previous = JSON.stringify(candidates), timer, updates = 0;\n"
    @"    const observer = new MutationObserver(() => {\n"
    @"        clearTimeout(timer);\n"
    @"        timer = setTimeout(() => {\n"
    @"            const next = JSON.stringify(links());\n"
    @"            if (next === previous) return;\n"
    @"            previous = next;\n"
    @"            window.webkit.messageHandlers.netcattyIconsChanged.postMessage(null);\n"
    @"            if (++updates >= 12) observer.disconnect();\n"
    @"        }, 250);\n"
    @"    });\n"
    @"    observer.observe(document.head, {subtree:true, childList:true, attributes:true, attributeFilter:['href','rel']});\n"
    @"    globalThis.netcattyIcons = observer;\n"
    @"}\n"
    @"if (globalThis.netcattyIconRequest) globalThis.netcattyIconRequest.abort();\n"
    @"const deadline = new AbortController();\n"
    @"globalThis.netcattyIconRequest = deadline;\n"
    @"const timeout = setTimeout(() => deadline.abort(), 5000);\n"
    @"try {\n"
    @"    for (const candidate of new Set([...candidates, location.origin + '/favicon.ico'])) {\n"
    @"        if (deadline.signal.aborted) break;\n"
    @"        try {\n"
    @"            const url = new URL(candidate);\n"
    @"            if (url.protocol === 'data:') {\n"
    @"                if (!/^data:image\\/(png|jpeg|gif|webp|x-icon|vnd\\.microsoft\\.icon);base64,/i.test(candidate)) continue;\n"
    @"            } else {\n"
    @"                if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.href.length > 8192) continue;\n"
    @"                if (url.origin !== location.origin) {\n"
    @"                    // Only CORS-enabled HTTPS CDNs. Never follow a remote page's\n"
    @"                    // link to a literal workstation address, nor follow redirects.\n"
    @"                    const host = url.hostname.replace(/\\.$/, '');\n"
    @"                    if (url.protocol !== 'https:' || !host.includes('.') || host.endsWith('.localhost')\n"
    @"                        || host.endsWith('.netcatty-ssh.invalid') || /^[\\d.]+$/.test(host) || host.includes(':')) continue;\n"
    @"                }\n"
    @"            }\n"
    @"            const response = await fetch(url.href, {mode:'cors', credentials:'same-origin',\n"
    @"                referrerPolicy:'no-referrer', redirect:'error', signal:deadline.signal, cache:'no-store'});\n"
    @"            if (!response.ok || !response.body) continue;\n"
    @"            const reader = response.body.getReader();\n"
    @"            const bytes = new Uint8Array(65536);\n"
    @"            let size = 0;\n"
    @"            for (;;) {\n"
    @"                const {done,value} = await reader.read();\n"
    @"                if (done) break;\n"
    @"                if (size + value.length > bytes.length) { await reader.cancel(); size = 0; break; }\n"
    @"                bytes.set(value, size);\n"
    @"                size += value.length;\n"
    @"            }\n"
    @"            const starts = (...sig) => size >= sig.length && sig.every((b,i)=>bytes[i]===b);\n"
    @"            const tag = (a,b) => String.fromCharCode(...bytes.subarray(a,b));\n"
    @"            let mime;\n"
    @"            if (starts(137,80,78,71,13,10,26,10)) mime = 'png';\n"
    @"            else if (starts(255,216,255)) mime = 'jpeg';\n"
    @"            else if (size >= 6 && ['GIF87a','GIF89a'].includes(tag(0,6))) mime = 'gif';\n"
    @"            else if (size >= 12 && tag(0,4)==='RIFF' && tag(8,12)==='WEBP') mime = 'webp';\n"
    @"            else if (starts(0,0,1,0)) mime = 'x-icon';\n"
    @"            else continue;\n"
    @"            let raw = '';\n"
    @"            for (let i=0; i<size; i+=4096) raw += tag(i,Math.min(size,i+4096));\n"
    @"            return 'data:image/' + mime + ';base64,' + btoa(raw);\n"
    @"        } catch {}\n"
    @"    }\n"
    @"} finally {\n"
    @"    clearTimeout(timeout);\n"
    @"}\n"
    @"return null;\n";

// Kept by the isolated world's content controller. Do not retain the page.
@interface NetcattyIconObserver : NSObject <WKScriptMessageHandler>
@property(nonatomic, copy) void (^changed)(WKWebView *);
@end
@implementation NetcattyIconObserver
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    if (message.frameInfo.mainFrame && self.changed) self.changed(message.webView);
}
@end

#import "macos_browser_certificate.h"
@interface NetcattyWebViewController : NSObject <WKNavigationDelegate, WKUIDelegate>
@property(nonatomic, strong) WKWebView *webView;
@property(nonatomic, strong) NetcattyBrowserDownloads *downloads;
@property(nonatomic, strong) NetcattyBrowserCertificate *certificate;
@property(nonatomic, strong) NetcattyPageSnapshot *overlaySnapshot;
@property(nonatomic, weak) NSView *hostView;
@property(nonatomic, strong) NetcattyBrowserSession *session;
@property(nonatomic, strong) NSMutableArray<NSString *> *requestedTabs;
@property(nonatomic, strong) NSMutableArray<NSString *> *shortcuts;
@property(nonatomic, copy) NSString *cachedUrl;
@property(nonatomic, copy) NSString *pendingURL;
@property(nonatomic, copy) NSString *cachedTitle;
@property(nonatomic, copy) NSString *cachedError;
@property(nonatomic, copy) NSString *pendingFavicon;
@property(nonatomic, assign) NSUInteger faviconGeneration;
@property(nonatomic, assign) BOOL faviconReady;
@property(nonatomic, copy) NSSet<NSArray *> *customIconOrigins;
- (void)refreshFavicon;
@property(nonatomic, assign) BOOL cachedLoading;
@property(nonatomic, assign) BOOL cachedCanGoBack;
@property(nonatomic, assign) BOOL cachedCanGoForward;
@property(nonatomic, assign) double cachedProgress;
@property(nonatomic, assign) double lastX;
@property(nonatomic, assign) double lastY;
@property(nonatomic, assign) double lastW;
@property(nonatomic, assign) double lastH;
@property(nonatomic, assign) BOOL desiredHidden;
@property(nonatomic, assign) BOOL remoteRoute;
@property(nonatomic, assign) BOOL routeReady;
@property(nonatomic, assign) BOOL destroyed;
@end

@implementation NetcattyWebViewController

- (instancetype)initWithProxyHost:(NSString *)proxyHost proxyPort:(uint16_t)proxyPort session:(NetcattyBrowserSession *)session {
    self = [super init];
    if (self != nil) {
        _session = session ?: [NetcattyBrowserSession new];
        _downloads = [NetcattyBrowserDownloads new];
        _certificate = [NetcattyBrowserCertificate new];
        _overlaySnapshot = [NetcattyPageSnapshot new];
        _requestedTabs = [NSMutableArray new];
        _shortcuts = [NSMutableArray new];
        _cachedUrl = @"";
        _cachedTitle = @"";
        _cachedError = @"";
        _desiredHidden = YES;
        _destroyed = NO;

        __weak typeof(self) weakSelf = self;
        netcatty_run_on_main(^{
            __strong typeof(self) strongSelf = weakSelf;
            if (strongSelf == nil || strongSelf.destroyed) {
                return;
            }
            [strongSelf setupWebViewOnMainWithProxyHost:proxyHost proxyPort:proxyPort];
        });
    }
    return self;
}

- (void)setupWebViewOnMainWithProxyHost:(NSString *)proxyHost proxyPort:(uint16_t)proxyPort {
    WKWebViewConfiguration *config = [[WKWebViewConfiguration alloc] init];
    if (self.session.store == nil) self.session.store = [WKWebsiteDataStore nonPersistentDataStore];
    WKWebsiteDataStore *store = self.session.store;

    netcatty_configure_page_route(store, proxyHost, proxyPort);
    self.pendingURL=self.pendingURL ?: self.cachedUrl;
    self.remoteRoute=proxyHost.length>0 && proxyPort>0;
    self.routeReady=!self.remoteRoute;

    config.websiteDataStore = store;
    if (@available(macOS 11.0, *)) {
        __weak typeof(self) weakOwner = self;
        NetcattyIconObserver *observer = [NetcattyIconObserver new];
        observer.changed = ^(WKWebView *view) {
            NetcattyWebViewController *owner = weakOwner;
            if (view && owner.webView == view) [owner refreshFavicon];
        };
        [config.userContentController addScriptMessageHandler:observer
            contentWorld:WKContentWorld.defaultClientWorld name:@"netcattyIconsChanged"];
    }
    NetcattyBrowserPage *wv = [[NetcattyBrowserPage alloc] initWithFrame:NSMakeRect(0, 0, 1, 1) configuration:config];
    __weak typeof(self) weakController=self;
    wv.sendShortcut=^(NSString *key){
        NetcattyWebViewController *controller=weakController;
        if (controller && controller.shortcuts.count<100) [controller.shortcuts addObject:key];
    };
    wv.navigationDelegate = self;
    wv.UIDelegate = self;
    wv.allowsBackForwardNavigationGestures = YES;
    wv.allowsMagnification = YES;
    wv.autoresizingMask = NSViewNotSizable;
    wv.hidden = self.desiredHidden;

    self.webView = wv;
    [self attachToHostWindowIfNeeded];
    if (self.lastW >= 1.0 && self.lastH >= 1.0) {
        [self applyFrameOnMainX:self.lastX y:self.lastY width:self.lastW height:self.lastH];
    }
    if (!self.remoteRoute) {
        [self loadPendingURL];
        return;
    }
    NSArray *patterns=@[@"localhost", @"[a-z0-9.-]+[.]localhost", @"127[.][0-9.]+", @"0[.]0[.]0[.]0", @"\\[::1\\]", @"\\[::\\]", @"\\[::ffff:7f[0-9a-f][0-9a-f]:[0-9a-f]+\\]", @"\\[::ffff:127[.][0-9.]+\\]"];
    NSMutableArray *rules=[NSMutableArray array];
    for (NSString *host in patterns) {
        NSString *pattern=[NSString stringWithFormat:@"^[a-z]+://([^/@]*@)?%@[.]?[:/?#]",host];
        [rules addObject:@{@"trigger":@{@"url-filter":pattern},@"action":@{@"type":@"block"}}];
    }
    NSString *json=[[NSString alloc] initWithData:[NSJSONSerialization dataWithJSONObject:rules options:0 error:NULL] encoding:NSUTF8StringEncoding];
    __weak typeof(self) weakOwner=self;
    [[WKContentRuleListStore defaultStore] compileContentRuleListForIdentifier:@"NetcattyRemoteBrowserLocalAddresses2" encodedContentRuleList:json completionHandler:^(WKContentRuleList *list,NSError *error){
        NetcattyWebViewController *owner=weakOwner;
        if (!owner || owner.destroyed || owner.webView!=wv) return;
        if (!list) {owner.cachedError=error.localizedDescription ?: @"Cannot isolate this remote browser";return;}
        [wv.configuration.userContentController addContentRuleList:list];
        owner.routeReady=YES;
        [owner loadPendingURL];
    }];
}

- (void)loadPendingURL {
    if (!self.routeReady || self.webView==nil || self.pendingURL.length==0) return;
    NSURL *url=[NSURL URLWithString:self.pendingURL];
    if (!url) return;
    if (self.remoteRoute) {
        NSString *name=netcatty_loopback_name(url.host);
        if (name!=nil) {
            if (![url.scheme.lowercaseString isEqualToString:@"http"]) {
                self.cachedError=@"This remote HTTPS loopback address requires a verified host name.";
                return;
            }
            NSURLComponents *parts=[NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO];
            parts.host=[name stringByAppendingString:netcattyRouteSuffix];
            url=parts.URL;
        }
    }
    if (url) [self.webView loadRequest:[NSURLRequest requestWithURL:url]];
}

- (void)attachToHostWindowIfNeeded {
    if (self.webView == nil || self.destroyed) {
        return;
    }
    NSView *host = self.hostView;
    if (self.webView.superview != host) {
        [self.webView removeFromSuperview];
        if (host != nil) [host addSubview:self.webView positioned:NSWindowAbove relativeTo:nil];
    }
}

- (void)applyFrameOnMainX:(double)x y:(double)y width:(double)width height:(double)height {
    if (self.lastX != x || self.lastY != y || self.lastW != width || self.lastH != height)
        [self.overlaySnapshot clear];
    self.lastX = x;
    self.lastY = y;
    self.lastW = width;
    self.lastH = height;

    if (self.webView == nil || self.destroyed) {
        return;
    }
    [self attachToHostWindowIfNeeded];

    if (width < 1.0 || height < 1.0) {
        netcatty_return_focus(self.webView);
        self.webView.hidden = YES;
        return;
    }

    NSView *parent = self.webView.superview;
    if (parent == nil) {
        return;
    }
    NSRect parentBounds = parent.bounds;
    CGFloat appkitY = parent.isFlipped ? (CGFloat)y : (parentBounds.size.height - (CGFloat)y - (CGFloat)height);
    NSRect frame = NSMakeRect((CGFloat)x, appkitY, (CGFloat)width, (CGFloat)height);
    if (!NSEqualRects(self.webView.frame, frame)) {
        self.webView.frame = frame;
    }
    self.webView.hidden = self.desiredHidden;
}

- (void)syncSnapshotFromWebView {
    if (self.webView == nil) {
        return;
    }
    NSURL *display=self.remoteRoute?netcatty_logical_url(self.webView.URL):self.webView.URL;
    NSString *url = display.absoluteString ?: @"";
    NSString *title = self.webView.title ?: @"";
    BOOL loading = self.webView.isLoading;
    BOOL canBack = self.webView.canGoBack;
    BOOL canFwd = self.webView.canGoForward;
    double progress = self.webView.estimatedProgress;

    @synchronized(self) {
        if (url.length > 0 && !self.pendingURL.length) {
            self.cachedUrl = url;
        }
        self.cachedTitle = title;
        self.cachedLoading = loading;
        self.cachedCanGoBack = canBack;
        self.cachedCanGoForward = canFwd;
        self.cachedProgress = progress;
    }
}

- (void)invalidateFavicon {
    self.faviconReady = NO;
    self.faviconGeneration++;
    @synchronized(self) { self.pendingFavicon = nil; }
}

- (BOOL)hasCustomIcon {
    NSURL *url = self.webView.URL;
    NSArray *origin = netcatty_icon_origin(self.remoteRoute ? netcatty_logical_url(url) : url);
    return origin && [self.customIconOrigins containsObject:origin];
}

- (void)applyCustomIconOrigins:(NSSet<NSArray *> *)origins {
    self.customIconOrigins = origins;
    if (![self hasCustomIcon]) return;
    self.faviconGeneration++;
    @synchronized(self) { self.pendingFavicon = nil; }
    if (@available(macOS 11.0, *)) {
        [self.webView evaluateJavaScript:@"globalThis.netcattyIconRequest?.abort()"
            inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld completionHandler:nil];
    }
}

- (void)refreshFavicon {
    WKWebView *view = self.webView;
    if (!self.faviconReady || !self.routeReady || self.destroyed || self.pendingURL.length ||
        !netcatty_browser_allows_navigation(view.URL) || [self hasCustomIcon]) return;
    NSUInteger generation = ++self.faviconGeneration;
    @synchronized(self) { self.pendingFavicon = nil; }
    if (@available(macOS 11.0, *)) {
        __weak typeof(self) weakSelf = self;
        __weak WKWebView *weakView = view;
        [view callAsyncJavaScript:netcattyIconScript arguments:@{} inFrame:nil
            inContentWorld:WKContentWorld.defaultClientWorld completionHandler:^(id result, NSError *error) {
                NetcattyWebViewController *owner = weakSelf;
                if (!owner || owner.destroyed || !owner.routeReady || !owner.faviconReady ||
                    owner.webView != weakView || owner.faviconGeneration != generation ||
                    error || ![result isKindOfClass:NSString.class] || [result length] > 92000) return;
                @synchronized(owner) {
                    if (!owner.pendingURL.length) owner.pendingFavicon = result;
                }
            }];
    }
}


- (void)updateProxyOnMainHost:(NSString *)proxyHost proxyPort:(uint16_t)proxyPort {
    if (self.webView == nil || self.destroyed) {
        return;
    }
    [self.overlaySnapshot clear];
    [self invalidateFavicon];
    netcatty_return_focus(self.webView);
    [self.shortcuts removeAllObjects];
    [self.downloads cancelAll];
    [self.webView stopLoading];
    [self.webView removeFromSuperview];
    self.webView.navigationDelegate=nil;
    self.webView.UIDelegate=nil;
    [self setupWebViewOnMainWithProxyHost:proxyHost proxyPort:proxyPort];
}

- (void)teardownOnMain {
    self.destroyed = YES;
    [self.overlaySnapshot clear];
    [self invalidateFavicon];
    netcatty_return_focus(self.webView);
    [self.shortcuts removeAllObjects];
    [self.downloads cancelAll];
    if (self.webView != nil) {
        [self.webView stopLoading];
        self.webView.navigationDelegate = nil;
        self.webView.UIDelegate = nil;
        [self.webView removeFromSuperview];
        self.webView = nil;
    }
}

// MARK: - WKNavigationDelegate
- (void)webView:(WKWebView *)view didReceiveAuthenticationChallenge:(NSURLAuthenticationChallenge *)challenge
    completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))reply {
    if (view != self.webView || self.destroyed) {reply(NSURLSessionAuthChallengeCancelAuthenticationChallenge,nil); return;}
    [self.certificate answer:challenge completion:reply];
}

- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action
       decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
    if (webView!=self.webView || !self.routeReady) { decisionHandler(WKNavigationActionPolicyCancel); return; }
    BOOL topLevel = action.targetFrame == nil || action.targetFrame.mainFrame;
    BOOL allowed = self.routeReady && (!topLevel || netcatty_browser_allows_navigation(action.request.URL));
    if (self.remoteRoute && netcatty_loopback_name(action.request.URL.host)!=nil) {
        decisionHandler(WKNavigationActionPolicyCancel);
        if (action.targetFrame==nil && netcatty_browser_allows_navigation(action.request.URL)) {
            if (self.requestedTabs.count<100) [self.requestedTabs addObject:action.request.URL.absoluteString];
        } else if (topLevel && netcatty_browser_allows_navigation(action.request.URL)) {
            self.pendingURL=self.cachedUrl=action.request.URL.absoluteString;
            [self loadPendingURL];
        }
        return;
    }
    if (allowed && self.downloads.store && action.shouldPerformDownload) {
        decisionHandler(WKNavigationActionPolicyDownload);
        return;
    }
    decisionHandler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}


- (void)webView:(WKWebView *)webView decidePolicyForNavigationResponse:(WKNavigationResponse *)navigation
    decisionHandler:(void (^)(WKNavigationResponsePolicy))reply {
    if (webView != self.webView || !self.routeReady) { reply(WKNavigationResponsePolicyCancel); return; }
    NSHTTPURLResponse *response = [navigation.response isKindOfClass:NSHTTPURLResponse.class] ? (id)navigation.response : nil;
    NSString *disposition = [[[[response valueForHTTPHeaderField:@"Content-Disposition"] componentsSeparatedByString:@";"] firstObject]
        stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].lowercaseString;
    BOOL pdf = response.statusCode >= 200 && response.statusCode < 300 && [response.MIMEType.lowercaseString isEqual:@"application/pdf"];
    BOOL download = pdf || [disposition isEqual:@"attachment"] || !navigation.canShowMIMEType;
    reply(download ? (self.downloads.store ? WKNavigationResponsePolicyDownload : WKNavigationResponsePolicyCancel) : WKNavigationResponsePolicyAllow);
}
- (void)webView:(WKWebView *)view navigationResponse:(WKNavigationResponse *)response didBecomeDownload:(WKDownload *)download {
    if (view != self.webView || !self.routeReady) { [download cancel:nil]; return; }
    self.downloads.remote = self.remoteRoute;
    [self.downloads start:download];
}
- (void)webView:(WKWebView *)view navigationAction:(WKNavigationAction *)action didBecomeDownload:(WKDownload *)download {
    if (view != self.webView || !self.routeReady) { [download cancel:nil]; return; }
    self.downloads.remote = self.remoteRoute;
    [self.downloads start:download];
}

- (void)webView:(WKWebView *)webView didStartProvisionalNavigation:(WKNavigation *)navigation {
    if (webView!=self.webView) return;
    (void)navigation;
    [self.overlaySnapshot clear];
    [self invalidateFavicon];
    @synchronized(self) {
        self.certificate.failedURL = nil;
        self.cachedError = @"";
    }
    [self syncSnapshotFromWebView];
}

- (void)webView:(WKWebView *)webView didCommitNavigation:(WKNavigation *)navigation {
    if (webView!=self.webView) return;
    (void)navigation;
    [self.overlaySnapshot clear];
    [self invalidateFavicon];
    self.pendingURL=nil;
    [self syncSnapshotFromWebView];
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    if (webView!=self.webView) return;
    (void)navigation;
    [self syncSnapshotFromWebView];
    self.faviconReady = YES;
    [self refreshFavicon];
}

- (void)webView:(WKWebView *)webView
    didFailProvisionalNavigation:(WKNavigation *)navigation
                       withError:(NSError *)error {
    if (webView!=self.webView) return;
    (void)navigation;
    if (error.code != NSURLErrorCancelled) {
        @synchronized(self) {
            [self.certificate recordFailure:error requested:self.pendingURL];
            self.cachedError = error.localizedDescription ?: @"Navigation failed";
        }
    }
    [self syncSnapshotFromWebView];
}

- (void)webView:(WKWebView *)webView
    didFailNavigation:(WKNavigation *)navigation
            withError:(NSError *)error {
    if (webView!=self.webView) return;
    (void)navigation;
    if (error.code != NSURLErrorCancelled) {
        @synchronized(self) {
            self.cachedError = error.localizedDescription ?: @"Navigation failed";
        }
    }
    [self syncSnapshotFromWebView];
}

// MARK: - WKUIDelegate (Keep target="_blank" inside embedded host browser)

- (WKWebView *)webView:(WKWebView *)webView
    createWebViewWithConfiguration:(WKWebViewConfiguration *)configuration
               forNavigationAction:(WKNavigationAction *)navigationAction
                    windowFeatures:(WKWindowFeatures *)windowFeatures {
    (void)configuration;
    (void)windowFeatures;
    if (navigationAction.targetFrame == nil && netcatty_browser_allows_navigation(navigationAction.request.URL)) {
        NSURL *address = self.remoteRoute ? netcatty_logical_url(navigationAction.request.URL) : navigationAction.request.URL;
        if (self.requestedTabs.count < 100) [self.requestedTabs addObject:address.absoluteString];
    }
    return nil;
}

@end

// MARK: - C FFI Surface

bool netcatty_webview_supports_proxy(void) {
    if (@available(macOS 14.0, *)) return true;
    return false;
}

void *netcatty_browser_session_create(void) {
    return (__bridge_retained void *)[NetcattyBrowserSession new];
}
void netcatty_browser_session_destroy(void *handle) {
    NetcattyBrowserSession *session = (__bridge_transfer NetcattyBrowserSession *)handle;
    netcatty_run_on_main(^{ (void)session.store; });
}
void *netcatty_webview_create_in_session(void *session, const char *proxy_host, uint16_t proxy_port) {
    NSString *hostStr = (proxy_host != NULL && proxy_host[0] != '\0')
                            ? [NSString stringWithUTF8String:proxy_host]
                            : nil;
    NetcattyWebViewController *ctrl =
        [[NetcattyWebViewController alloc] initWithProxyHost:hostStr proxyPort:proxy_port session:(__bridge NetcattyBrowserSession *)session];
    return (__bridge_retained void *)ctrl;
}

void *netcatty_webview_create(const char *proxy_host, uint16_t proxy_port) {
    return netcatty_webview_create_in_session(NULL, proxy_host, proxy_port);
}
// Called on the AppKit event loop along with the owner's snapshot.
char *netcatty_webview_take_requested_tab(void *handle) {
    if (handle == NULL || ![NSThread isMainThread]) return NULL;
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSString *url = ctrl.requestedTabs.firstObject;
    if (url != nil) [ctrl.requestedTabs removeObjectAtIndex:0];
    return netcatty_strdup(url);
}
char *netcatty_webview_take_shortcut(void *handle) {
    if (handle == NULL || ![NSThread isMainThread]) return NULL;
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSString *key = ctrl.shortcuts.firstObject;
    if (key != nil) [ctrl.shortcuts removeObjectAtIndex:0];
    return netcatty_strdup(key);
}

void netcatty_webview_configure_downloads(void *handle, const char *profile, const char *host, const char *directory, const char *staging) {
    if (!handle || !profile || !host || !directory || !staging || ![NSThread isMainThread]) return;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    NetcattyDownloadStore *store = netcatty_download_store(@(profile));
    if (ctrl.downloads.store != store || ![ctrl.downloads.hostID isEqual:@(host)])
        ctrl.downloads.pendingStarts = 0;
    ctrl.downloads.hostID = @(host);
    ctrl.downloads.directory = @(directory);
    ctrl.downloads.staging = @(staging);
    ctrl.downloads.store = store;
}
bool netcatty_webview_take_download_started(void *handle) {
    if (!handle || ![NSThread isMainThread]) return false;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    if (!ctrl.downloads.pendingStarts) return false;
    ctrl.downloads.pendingStarts--;
    return true;
}
char *netcatty_browser_download_rows(const char *profile, const char *host) {
    if (!profile || !host || ![NSThread isMainThread]) return NULL;
    NetcattyBrowserDownloads *reader = [NetcattyBrowserDownloads new];
    reader.store = netcatty_download_store(@(profile));
    reader.hostID = @(host);
    for (NetcattyBrowserDownloads *writer in reader.store.writers.allObjects) [writer updateProgress];
    NSData *json = [NSJSONSerialization dataWithJSONObject:reader.rows options:0 error:nil];
    return netcatty_strdup([[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding]);
}
void netcatty_browser_download_command(const char *profile, const char *host, const char *command, const char *item) {
    if (!profile || !host || !command || !item || ![NSThread isMainThread]) return;
    NetcattyDownloadStore *store = netcatty_download_store(@(profile));
    for (NSMutableDictionary *row in store.items.copy) {
        if (![row[@"hostId"] isEqual:@(host)]) continue;
        BOOL clear = [@(command) isEqual:@"clear"];
        if (!clear && ![row[@"id"] isEqual:@(item)]) continue;
        BOOL running = [@[@"waiting", @"progressing"] containsObject:row[@"status"]];
        if (running && [@(command) isEqual:@"cancel"]) {
            for (NetcattyBrowserDownloads *writer in store.writers.allObjects) {
                for (WKDownload *down in writer.active.keyEnumerator.allObjects) {
                    if ([writer.active objectForKey:down] == row) { [writer cancel:down]; return; }
                }
            }
        }
        if (!running && (clear || [@(command) isEqual:@"remove"])) [store.items removeObjectIdenticalTo:row];
    }
    [store save];
}

bool netcatty_webview_focus_page(void *handle) {
    if (!handle || ![NSThread isMainThread]) return false;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    return !ctrl.destroyed && !ctrl.desiredHidden && netcatty_focus_page(ctrl.webView,ctrl.hostView);
}

void netcatty_webview_focus_host(void *handle) {
    if (handle == NULL) return;
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (!ctrl.destroyed && !ctrl.desiredHidden && ctrl.hostView != nil)
            [ctrl.hostView.window makeFirstResponder:ctrl.hostView];
    });
}

void netcatty_webview_free_string(char *value) { free(value); }

void netcatty_webview_set_proxy(void *handle, const char *proxy_host, uint16_t proxy_port) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSString *hostStr = (proxy_host != NULL && proxy_host[0] != '\0')
                            ? [NSString stringWithUTF8String:proxy_host]
                            : nil;
    netcatty_run_on_main(^{
        [ctrl updateProxyOnMainHost:hostStr proxyPort:proxy_port];
    });
}

void netcatty_webview_bind_host_view(void *handle, void *view) {
    if (handle == NULL || view == NULL) return;
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSView *host = (__bridge NSView *)view;
    netcatty_run_on_main(^{
        if (ctrl.destroyed || ctrl.hostView == host) return;
        [ctrl.overlaySnapshot clear];
        netcatty_return_focus(ctrl.webView);
        [ctrl.shortcuts removeAllObjects];
        ctrl.hostView = host;
        [ctrl attachToHostWindowIfNeeded];
        if (ctrl.lastW >= 1.0 && ctrl.lastH >= 1.0) [ctrl applyFrameOnMainX:ctrl.lastX y:ctrl.lastY width:ctrl.lastW height:ctrl.lastH];
    });
}

void netcatty_webview_set_frame(void *handle, double x, double y, double width, double height) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        [ctrl applyFrameOnMainX:x y:y width:width height:height];
    });
}

void netcatty_webview_set_hidden(void *handle, bool hidden) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (!hidden) [ctrl.overlaySnapshot clear];
        ctrl.desiredHidden = hidden ? YES : NO;
        if (ctrl.webView != nil && !ctrl.destroyed) {
            if (!hidden) {
                [ctrl attachToHostWindowIfNeeded];
                if (ctrl.lastW >= 1.0 && ctrl.lastH >= 1.0) {
                    [ctrl applyFrameOnMainX:ctrl.lastX
                                          y:ctrl.lastY
                                      width:ctrl.lastW
                                     height:ctrl.lastH];
                }
            }
            if (hidden) {
                netcatty_return_focus(ctrl.webView);
                [ctrl.shortcuts removeAllObjects];
            }
            ctrl.webView.hidden = hidden || ctrl.lastW < 1.0 || ctrl.lastH < 1.0;
        }
    });
}

bool netcatty_webview_snapshot_and_hide(void *handle) {
    if (!handle) return false;
    if (![NSThread isMainThread]) {
        netcatty_webview_set_hidden(handle,true);
        return false;
    }
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    BOOL started = !ctrl.destroyed && ctrl.routeReady && !ctrl.pendingURL.length &&
        [ctrl.overlaySnapshot capture:ctrl.webView];
    netcatty_webview_set_hidden(handle,true);
    return started;
}

void netcatty_webview_clear_snapshot(void *handle) {
    if (!handle) return;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    netcatty_run_on_main(^{ [ctrl.overlaySnapshot clear]; });
}

uint8_t *netcatty_webview_take_snapshot_png(void *handle, size_t *length) {
    if (!length) return NULL;
    *length = 0;
    if (!handle || ![NSThread isMainThread]) return NULL;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    if (ctrl.destroyed || ctrl.pendingURL.length || !ctrl.routeReady) return NULL;
    return [ctrl.overlaySnapshot takePNG:ctrl.webView length:length];
}

void netcatty_webview_load_url(void *handle, const char *url_cstr) {
    if (handle == NULL || url_cstr == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSString *urlStr = [NSString stringWithUTF8String:url_cstr];
    if (urlStr == nil) {
        return;
    }
    @synchronized(ctrl) {
        ctrl.pendingFavicon = nil;
        ctrl.pendingURL = urlStr;
        ctrl.cachedUrl = urlStr;
        ctrl.cachedError = @"";
    }
    netcatty_run_on_main(^{
        if (ctrl.webView == nil || ctrl.destroyed) {
            return;
        }
        [ctrl.overlaySnapshot clear];
        [ctrl attachToHostWindowIfNeeded];
        [ctrl loadPendingURL];
    });
}

bool netcatty_webview_certificate(void *handle, const char *url, const uint8_t *data, size_t length) {
    if (!handle || !url || ![NSThread isMainThread]) return false;
    NetcattyWebViewController *ctrl = (__bridge id)handle;
    if (ctrl.destroyed || ![ctrl.certificate.failedURL isEqual:@(url)] || ![ctrl.pendingURL isEqual:@(url)]) return false;
    if (!data) return true;
    if (length > 65536 || ![ctrl.certificate install:[NSData dataWithBytes:data length:length] forURL:@(url)]) return false;
    netcatty_webview_load_url(handle, url);
    return true;
}

void netcatty_webview_go_back(void *handle) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (ctrl.webView != nil && ctrl.webView.canGoBack) {
            [ctrl.overlaySnapshot clear];
            [ctrl.webView goBack];
            [ctrl syncSnapshotFromWebView];
        }
    });
}

void netcatty_webview_go_forward(void *handle) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (ctrl.webView != nil && ctrl.webView.canGoForward) {
            [ctrl.overlaySnapshot clear];
            [ctrl.webView goForward];
            [ctrl syncSnapshotFromWebView];
        }
    });
}

void netcatty_webview_reload(void *handle) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (ctrl.webView != nil) {
            [ctrl.overlaySnapshot clear];
            [ctrl.webView reload];
            [ctrl syncSnapshotFromWebView];
        }
    });
}

void netcatty_webview_stop_loading(void *handle) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (ctrl.webView != nil) {
            [ctrl.webView stopLoading];
            [ctrl syncSnapshotFromWebView];
        }
    });
}

void netcatty_webview_set_zoom(void *handle, double factor) {
    if (handle == NULL) {
        return;
    }
    double clamped = factor < 0.25 ? 0.25 : (factor > 4.0 ? 4.0 : factor);
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        if (ctrl.webView != nil) {
            if (ctrl.webView.pageZoom != (CGFloat)clamped) [ctrl.overlaySnapshot clear];
            ctrl.webView.pageZoom = (CGFloat)clamped;
        }
    });
}

void netcatty_webview_evaluate_js(void *handle, const char *script_cstr) {
    if (handle == NULL || script_cstr == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    NSString *script = [NSString stringWithUTF8String:script_cstr];
    if (script == nil) {
        return;
    }
    netcatty_run_on_main(^{
        if (ctrl.webView != nil && !ctrl.destroyed) {
            [ctrl.webView evaluateJavaScript:script completionHandler:nil];
        }
    });
}

void netcatty_webview_set_custom_icon_origins(void *handle, const char *origins) {
    if (!handle || !origins) return;
    NSData *json = [NSData dataWithBytes:origins length:strlen(origins)];
    id list = [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL];
    if (![list isKindOfClass:NSArray.class]) return;
    NSMutableSet *set = [NSMutableSet set];
    for (id raw in list) {
        if (![raw isKindOfClass:NSString.class]) continue;
        NSArray *origin = netcatty_icon_origin([NSURL URLWithString:raw]);
        if (origin) [set addObject:origin];
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{ [ctrl applyCustomIconOrigins:set]; });
}

void netcatty_webview_refresh_favicon(void *handle) {
    if (!handle) return;
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{ [ctrl refreshFavicon]; });
}

void netcatty_webview_get_state(void *handle, NetcattyWebViewStateC *out_state) {
    if (out_state == NULL) {
        return;
    }
    memset(out_state, 0, sizeof(*out_state));
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge NetcattyWebViewController *)handle;
    if ([NSThread isMainThread]) {
        [ctrl syncSnapshotFromWebView];
    }
    @synchronized(ctrl) {
        out_state->url = netcatty_strdup(ctrl.cachedUrl);
        out_state->title = netcatty_strdup(ctrl.cachedTitle);
        out_state->last_error = netcatty_strdup(ctrl.cachedError);
        out_state->is_loading = ctrl.cachedLoading ? true : false;
        out_state->can_go_back = ctrl.cachedCanGoBack ? true : false;
        out_state->can_go_forward = ctrl.cachedCanGoForward ? true : false;
        out_state->estimated_progress = ctrl.cachedProgress;
        if (ctrl.pendingFavicon && !ctrl.pendingURL.length && !ctrl.cachedLoading && !ctrl.cachedError.length) {
            out_state->favicon_data_url = netcatty_strdup(ctrl.pendingFavicon);
            ctrl.pendingFavicon = nil;
        }
    }
}

void netcatty_webview_free_state(NetcattyWebViewStateC *state) {
    if (state == NULL) {
        return;
    }
    free(state->url);
    free(state->title);
    free(state->last_error);
    free(state->favicon_data_url);
    state->favicon_data_url = NULL;
    state->url = NULL;
    state->title = NULL;
    state->last_error = NULL;
}

void netcatty_webview_destroy(void *handle) {
    if (handle == NULL) {
        return;
    }
    NetcattyWebViewController *ctrl = (__bridge_transfer NetcattyWebViewController *)handle;
    netcatty_run_on_main(^{
        [ctrl teardownOnMain];
    });
}
