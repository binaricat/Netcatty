// Included by the WebKit bridge. All access takes place on the AppKit event loop.
#import <copyfile.h>
#import <sys/stat.h>

static NSString *netcatty_download_text(id value, NSString *fallback, NSUInteger maxLength) {
    if (![value isKindOfClass:NSString.class] || ![value length]) return fallback;
    return [value length] > maxLength ? [value substringToIndex:maxLength] : value;
}

static NSNumber *netcatty_download_bytes(id value) {
    if (![value isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)value)==CFBooleanGetTypeID()) return @0;
    double n = [value doubleValue];
    return isfinite(n) && n >= 0 && n <= 9007199254740991.0 && floor(n)==n ? @((unsigned long long)n) : @0;
}

@interface NetcattyDownloadStore : NSObject
@property(nonatomic, copy) NSString *file;
@property(nonatomic, strong) NSHashTable *writers;
@property(nonatomic) NSTimeInterval lastSaved;
@property(nonatomic, strong) NSMutableArray<NSMutableDictionary *> *items;
- (void)save;
@end

@implementation NetcattyDownloadStore
- (instancetype)initWithProfile:(NSString *)profile {
    if (!(self = [super init])) return nil;
    _file = [profile stringByAppendingPathComponent:@"host-browser-downloads.json"];
    NSData *data = [NSData dataWithContentsOfFile:_file];
    id rows = data ? [NSJSONSerialization JSONObjectWithData:data options:NSJSONReadingMutableContainers error:NULL] : nil;
    _items = [NSMutableArray new];
    _writers = [NSHashTable weakObjectsHashTable];
    for (id row in [rows isKindOfClass:NSArray.class] ? rows : @[]) {
        if (![row isKindOfClass:NSMutableDictionary.class]) continue;
        NSString *identifier = row[@"id"], *host = row[@"hostId"];
        if (![identifier isKindOfClass:NSString.class] || !identifier.length || identifier.length > 128 ||
            ![host isKindOfClass:NSString.class] || !host.length || host.length > 256) continue;
        row[@"filename"] = netcatty_download_text(row[@"filename"], @"download", 255);
        row[@"savePath"] = netcatty_download_text(row[@"savePath"], @"", 4096);
        row[@"url"] = netcatty_download_text(row[@"url"], @"", 4096);
        row[@"received"] = netcatty_download_bytes(row[@"received"]);
        row[@"total"] = netcatty_download_bytes(row[@"total"]);
        if (![@[@"completed", @"cancelled", @"interrupted"] containsObject:row[@"status"] ?: NSNull.null]) {
            row[@"status"] = @"interrupted";
        }
        [_items addObject:row];
        if (_items.count == 500) break;
    }
    return self;
}
- (void)save {
    NSData *data = [NSJSONSerialization dataWithJSONObject:self.items options:0 error:NULL];
    NSError *error = nil;
    if (![data writeToFile:self.file options:NSDataWritingAtomic error:&error]) {
        NSLog(@"Could not save browser download history: %@", error.localizedDescription);
    } else {
        chmod(self.file.fileSystemRepresentation, 0600);
        self.lastSaved = NSProcessInfo.processInfo.systemUptime;
    }
}
@end

static NetcattyDownloadStore *netcatty_download_store(NSString *profile) {
    static NSMutableDictionary<NSString *,NetcattyDownloadStore *> *stores;
    if (!stores) stores = [NSMutableDictionary new];
    if (!stores[profile]) stores[profile] = [[NetcattyDownloadStore alloc] initWithProfile:profile];
    return stores[profile];
}

@interface NetcattyBrowserDownloads : NSObject <WKDownloadDelegate>
@property(nonatomic, strong) NetcattyDownloadStore *store;
@property(nonatomic, copy) NSString *hostID, *directory, *staging;
@property(nonatomic) BOOL remote;
// Pending starts belong to the initiating web view, unlike shared history.
@property(nonatomic) NSUInteger pendingStarts;
@property(nonatomic, strong) NSMapTable<WKDownload *,NSMutableDictionary *> *active;
- (void)finish:(WKDownload *)download status:(NSString *)status;
@end

@implementation NetcattyBrowserDownloads
- (instancetype)init {
    if ((self = [super init])) _active = [NSMapTable strongToStrongObjectsMapTable];
    return self;
}
- (NSString *)stageFor:(NSDictionary *)row {
    return [self.staging stringByAppendingPathComponent:row[@"id"]];
}
- (void)start:(WKDownload *)download {
    if (!self.store || !self.hostID.length) { [download cancel:nil]; return; }
    NSMutableDictionary *row = [@{@"id":NSUUID.UUID.UUIDString, @"hostId":self.hostID, @"filename":@"download",
        @"savePath":@"", @"url":netcatty_logical_url(download.originalRequest.URL).absoluteString ?: @"",
        @"status":@"waiting", @"received":@0, @"total":@0,
        @"startedAt":@((long long)(NSDate.date.timeIntervalSince1970 * 1000))} mutableCopy];
    [self.store.writers addObject:self];
    [self.active setObject:row forKey:download];
    [self.store.items insertObject:row atIndex:0];
    self.pendingStarts++;
    if (self.store.items.count > 500) [self.store.items removeLastObject];
    [self.store save];
    download.delegate = self;
}
- (void)download:(WKDownload *)download decideDestinationUsingResponse:(NSURLResponse *)response
    suggestedFilename:(NSString *)name completionHandler:(void (^)(NSURL *))reply {
    NSMutableDictionary *row = [self.active objectForKey:download];
    if (!row) { reply(nil); return; }
    NSString *base = [[name stringByReplacingOccurrencesOfString:@"\\" withString:@"/"] lastPathComponent];
    row[@"filename"] = !base.length || [@[@".", @"..", @"/"] containsObject:base] ? @"download" : base;
    row[@"total"] = @(MAX(0, response.expectedContentLength));
    row[@"status"] = @"progressing";
    NSFileManager *fm = NSFileManager.defaultManager;
    NSDictionary *permissions = @{NSFilePosixPermissions:@0700};
    if (![fm createDirectoryAtPath:self.staging withIntermediateDirectories:YES attributes:permissions error:NULL] ||
        ![fm createDirectoryAtPath:self.directory withIntermediateDirectories:YES attributes:nil error:NULL]) {
        [self finish:download status:@"interrupted"]; reply(nil); return;
    }
    [self.store save];
    reply([NSURL fileURLWithPath:[self stageFor:row]]);
}
- (void)download:(WKDownload *)download willPerformHTTPRedirection:(NSHTTPURLResponse *)response
    newRequest:(NSURLRequest *)request decisionHandler:(void (^)(WKDownloadRedirectPolicy))reply {
    BOOL allowed = [self.active objectForKey:download] && netcatty_browser_allows_navigation(request.URL) &&
        (!self.remote || netcatty_loopback_name(request.URL.host) == nil);
    reply(allowed ? WKDownloadRedirectPolicyAllow : WKDownloadRedirectPolicyCancel);
}
- (void)finish:(WKDownload *)download status:(NSString *)status {
    NSMutableDictionary *row = [self.active objectForKey:download];
    if (!row) return;
    NSString *stage = [self stageFor:row];
    if ([status isEqualToString:@"completed"]) {
        NSString *name = row[@"filename"], *ext = name.pathExtension, *stem = name.stringByDeletingPathExtension;
        for (NSUInteger i = 0; ; i++) {
            NSString *leaf = name;
            if (i) {
                leaf = [NSString stringWithFormat:@"%@ (%lu)",stem,(unsigned long)i];
                if (ext.length) leaf = [leaf stringByAppendingPathExtension:ext];
            }
            NSString *path = [self.directory stringByAppendingPathComponent:leaf];
            // WebKit requires a nonexistent staging path. Publish without replacing an existing download.
            int result = link(stage.fileSystemRepresentation, path.fileSystemRepresentation);
            if (result != 0 && errno == EXDEV)
                result = copyfile(stage.fileSystemRepresentation, path.fileSystemRepresentation, NULL, COPYFILE_ALL | COPYFILE_EXCL);
            if (result == 0) {
                row[@"filename"] = leaf;
                row[@"savePath"] = path;
                row[@"received"] = [NSFileManager.defaultManager attributesOfItemAtPath:path error:NULL][NSFileSize] ?: @0;
                break;
            }
            if (errno != EEXIST) { status = @"interrupted"; break; }
        }
    }
    [NSFileManager.defaultManager removeItemAtPath:stage error:NULL];
    row[@"status"] = status;
    row[@"endedAt"] = @((long long)(NSDate.date.timeIntervalSince1970 * 1000));
    [self.active removeObjectForKey:download];
    [self.store save];
}
- (void)downloadDidFinish:(WKDownload *)download { [self finish:download status:@"completed"]; }
- (void)download:(WKDownload *)download didFailWithError:(NSError *)error resumeData:(NSData *)data {
    [self finish:download status:error.code == NSURLErrorCancelled ? @"cancelled" : @"interrupted"];
}
- (void)cancel:(WKDownload *)download {
    [download cancel:nil];
    [self finish:download status:@"cancelled"];
}
- (void)cancelAll {
    for (WKDownload *download in self.active.keyEnumerator.allObjects) [self cancel:download];
}
- (void)updateProgress {
    BOOL changed = NO;
    for (WKDownload *download in self.active.keyEnumerator.allObjects) {
        NSMutableDictionary *row = [self.active objectForKey:download];
        NSNumber *received = @(MAX(0,download.progress.completedUnitCount));
        if (![received isEqual:row[@"received"]]) { row[@"received"] = received; changed = YES; }
    }
    if (changed && NSProcessInfo.processInfo.systemUptime - self.store.lastSaved >= 1) [self.store save];
}
- (NSArray *)rows {
    NSMutableArray *result = [NSMutableArray new];
    for (NSDictionary *row in self.store.items) {
        if (![row[@"hostId"] isEqual:self.hostID]) continue;
        NSMutableDictionary *view = row.mutableCopy;
        view[@"missing"] = @([row[@"status"] isEqual:@"completed"] && ![NSFileManager.defaultManager fileExistsAtPath:row[@"savePath"]]);
        [result addObject:view];
    }
    return result;
}
@end
