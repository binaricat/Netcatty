#import <Security/Security.h>

// The operator supplies a certificate obtained separately from the device.
// Never use the certificate presented by an untrusted connection as an anchor.
@interface NetcattyBrowserCertificate : NSObject
@property(nonatomic, copy) NSString *failedURL;
@property(nonatomic, copy) NSArray *origin;
@property(nonatomic, strong) NSData *anchor;
@end

@implementation NetcattyBrowserCertificate
- (void)recordFailure:(NSError *)error requested:(NSString *)requested {
    self.failedURL = nil;
    if (![error.domain isEqual:NSURLErrorDomain] ||
        (error.code != NSURLErrorServerCertificateUntrusted &&
         error.code != NSURLErrorServerCertificateHasUnknownRoot)) return;
    NSURL *url = [NSURL URLWithString:requested ?: @""];
    NSURL *failed = error.userInfo[NSURLErrorFailingURLErrorKey];
    if ([url.scheme.lowercaseString isEqual:@"https"] &&
        [netcatty_icon_origin(url) isEqual:netcatty_icon_origin(failed)]) self.failedURL = requested;
}

- (BOOL)install:(NSData *)data forURL:(NSString *)requested {
    if (![requested isEqual:self.failedURL] || !data.length || data.length > 65536) return NO;
    NSString *pem = ((const uint8_t *)data.bytes)[0] == 0x30 ? nil :
        [[NSString alloc] initWithData:data encoding:NSASCIIStringEncoding];
    if (pem) {
        pem = [pem stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        NSString *start = @"-----BEGIN CERTIFICATE-----", *end = @"-----END CERTIFICATE-----";
        if (![pem hasPrefix:start] || ![pem hasSuffix:end]) return NO;
        NSString *body = [pem substringWithRange:NSMakeRange(start.length, pem.length-start.length-end.length)];
        body = [[body componentsSeparatedByCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] componentsJoinedByString:@""];
        data = [[NSData alloc] initWithBase64EncodedString:body options:0];
    }
    if (!data.length) return NO;
    SecCertificateRef cert = SecCertificateCreateWithData(NULL, (__bridge CFDataRef)data);
    if (!cert) return NO;
    CFRelease(cert);
    self.origin = netcatty_icon_origin([NSURL URLWithString:requested]);
    self.anchor = data;
    self.failedURL = nil;
    return YES;
}

- (void)answer:(NSURLAuthenticationChallenge *)challenge
    completion:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))reply {
    NSURLProtectionSpace *space = challenge.protectionSpace;
    if (!self.anchor || ![space.authenticationMethod isEqual:NSURLAuthenticationMethodServerTrust] ||
        ![space.protocol.lowercaseString isEqual:@"https"] || !space.serverTrust ||
        ![space.host.lowercaseString isEqual:self.origin[1]] || space.port != [self.origin[2] integerValue]) {
        reply(NSURLSessionAuthChallengePerformDefaultHandling, nil);
        return;
    }
    NSData *data = self.anchor;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        SecTrustRef trust = space.serverTrust;
        SecCertificateRef cert = SecCertificateCreateWithData(NULL, (__bridge CFDataRef)data);
        BOOL verified = cert && SecTrustSetNetworkFetchAllowed(trust, false) == errSecSuccess &&
            SecTrustSetAnchorCertificates(trust, (__bridge CFArrayRef)@[(__bridge id)cert]) == errSecSuccess &&
            SecTrustSetAnchorCertificatesOnly(trust, true) == errSecSuccess &&
            SecTrustEvaluateWithError(trust, NULL);
        if (cert) CFRelease(cert);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (verified && self.anchor == data)
                reply(NSURLSessionAuthChallengeUseCredential, [NSURLCredential credentialForTrust:space.serverTrust]);
            else reply(NSURLSessionAuthChallengePerformDefaultHandling,nil);
        });
    });
}
@end
