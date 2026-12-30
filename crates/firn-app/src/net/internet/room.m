// One ephemeral URLSession per pairing. The room worker owns the bridge,
// URLSession owns its delegate until invalidation. No callback enters Rust.
#import <Foundation/Foundation.h>

enum { MessageLimit = 512, SendLimit = 64 };

static NSURLRequest *roomRequest(const char *host, const char *code) {
    // Rust has checked both inputs. No invite ever goes in a URL.
    NSURLComponents *parts = [NSURLComponents new];
    parts.scheme = @"wss";
    parts.host = [NSString stringWithUTF8String:host];
    parts.path = code ? @"/join" : @"/host";
    NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:parts.URL];
    request.HTTPShouldHandleCookies = NO;
    if (code) {
        NSString *bearer = [@"Bearer " stringByAppendingString:[NSString stringWithUTF8String:code]];
        [request setValue:bearer forHTTPHeaderField:@"Authorization"];
    }
    return request;
}

static NSURLSessionConfiguration *roomConfiguration(void) {
    NSURLSessionConfiguration *config = NSURLSessionConfiguration.ephemeralSessionConfiguration;
    config.TLSMinimumSupportedProtocolVersion = tls_protocol_version_TLSv12;
    config.HTTPCookieStorage = nil;
    config.HTTPShouldSetCookies = NO;
    config.URLCredentialStorage = nil;
    config.URLCache = nil;
    config.waitsForConnectivity = NO;
    // An unpaired host can be quiet for two minutes.
    config.timeoutIntervalForRequest = 150;
    return config;
}

@interface FirnRoom : NSObject <NSURLSessionWebSocketDelegate> {
    NSURLSession *_session;
    NSURLSessionWebSocketTask *_socket;
    // Shared with callbacks under @synchronized(self). Never hold the
    // monitor when calling back into URLSession.
    BOOL _open, _ended;
    NSTimeInterval _connectBy, _writeBy;
    NSUInteger _pending;
    NSURLSessionWebSocketMessage *_ready;
}
@end

@implementation FirnRoom

- (BOOL)start:(NSURLRequest *)request {
    _connectBy = NSProcessInfo.processInfo.systemUptime + 8;
    _session = [NSURLSession sessionWithConfiguration:roomConfiguration() delegate:self delegateQueue:nil];
    _socket = [_session webSocketTaskWithRequest:request];
    if (!_socket) return NO;
    // Includes all continuation frames of a fragmented message.
    _socket.maximumMessageSize = MessageLimit;
    [_socket resume];
    return YES;
}

- (void)end {
    @synchronized (self) { _ended = YES; }
}

- (void)stop {
    [self end];
    @try {
        [_socket cancelWithCloseCode:NSURLSessionWebSocketCloseCodeGoingAway reason:nil];
    } @finally {
        [_session invalidateAndCancel];
    }
}

// Arm one receive at a time. Only taking the last message rearms it.
- (void)receive {
    [_socket receiveMessageWithCompletionHandler:^(NSURLSessionWebSocketMessage *message, NSError *error) {
        @synchronized (self) {
            if (error || !message || self->_ready) self->_ended = YES;
            if (!self->_ended) self->_ready = message;
        }
    }];
}

- (void)URLSession:(NSURLSession *)session webSocketTask:(NSURLSessionWebSocketTask *)task
    didOpenWithProtocol:(NSString *)protocol {
    @synchronized (self) {
        if (_ended || _open || protocol || NSProcessInfo.processInfo.systemUptime >= _connectBy) {
            _ended = YES;
            return;
        }
        _open = YES;
    }
    [self receive];
}

- (void)URLSession:(NSURLSession *)session webSocketTask:(NSURLSessionWebSocketTask *)task
    didCloseWithCode:(NSURLSessionWebSocketCloseCode)code reason:(NSData *)reason {
    [self end];
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
    didCompleteWithError:(NSError *)error {
    [self end];
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
    willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
    completionHandler:(void (^)(NSURLRequest *))complete {
    [self end];
    complete(nil);
}

// Keep system certificate and hostname verification. Never offer stored
// credentials or a client identity if the endpoint asks for more.
- (void)URLSession:(NSURLSession *)session didReceiveChallenge:(NSURLAuthenticationChallenge *)challenge
    completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))complete {
    BOOL trust = [challenge.protectionSpace.authenticationMethod isEqual:NSURLAuthenticationMethodServerTrust];
    if (!trust) [self end];
    complete(trust ? NSURLSessionAuthChallengePerformDefaultHandling :
                     NSURLSessionAuthChallengeCancelAuthenticationChallenge, nil);
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
    didReceiveChallenge:(NSURLAuthenticationChallenge *)challenge
    completionHandler:(void (^)(NSURLSessionAuthChallengeDisposition, NSURLCredential *))complete {
    [self URLSession:session didReceiveChallenge:challenge completionHandler:complete];
}

// One whole message, zero when idle, -1 on every terminal condition.
- (int)read:(uint8_t *)out capacity:(size_t)size text:(bool *)text {
    NSURLSessionWebSocketMessage *message;
    @synchronized (self) {
        NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
        if ((!_open && now >= _connectBy) || (_pending && now >= _writeBy)) _ended = YES;
        if (_ended) return -1;
        if (!_ready) return 0;
        message = _ready;
        _ready = nil;
    }
    *text = message.type == NSURLSessionWebSocketMessageTypeString;
    NSData *bytes = *text ? [message.string dataUsingEncoding:NSUTF8StringEncoding] : message.data;
    if (!bytes.length || bytes.length > MessageLimit || bytes.length > size) {
        [self end];
        return -1;
    }
    [bytes getBytes:out length:bytes.length];
    [self receive];
    return (int)bytes.length;
}

- (BOOL)send:(NSURLSessionWebSocketMessage *)message {
    @synchronized (self) {
        if (!_open || _ended || _pending >= SendLimit) return NO;
        NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
        if (_pending && now >= _writeBy) return NO;
        if (!_pending) _writeBy = now + 2;
        ++_pending;
    }
    [_socket sendMessage:message completionHandler:^(NSError *error) {
        @synchronized (self) {
            NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
            if (error || now >= self->_writeBy) self->_ended = YES;
            --self->_pending;
            self->_writeBy = now + 2;
        }
    }];
    return YES;
}
@end

// Own and drain temporaries on the worker. No Objective-C exceptions,
// platform error descriptions or HTTP headers cross the Rust boundary.
void *firn_room_open(const char *host, const char *code) {
    @autoreleasepool {
        @try {
            FirnRoom *room = [FirnRoom new];
            BOOL started = NO;
            @try {
                started = [room start:roomRequest(host, code)];
            } @finally {
                if (!started) [room stop];
            }
            if (started) return (__bridge_retained void *)room;
        } @catch (NSException *exception) {}
        return NULL;
    }
}

int firn_room_read(void *handle, uint8_t *out, size_t size, bool *text) {
    @autoreleasepool {
        @try {
            return [(__bridge FirnRoom *)handle read:out capacity:size text:text];
        } @catch (NSException *exception) {
            return -1;
        }
    }
}

bool firn_room_send(void *handle, const uint8_t *data, size_t size, bool text) {
    if (!size || size > MessageLimit) return false;
    @autoreleasepool {
        @try {
            NSURLSessionWebSocketMessage *message;
            if (text) {
                NSString *s = [[NSString alloc] initWithBytes:data length:size encoding:NSUTF8StringEncoding];
                if (!s) return false;
                message = [[NSURLSessionWebSocketMessage alloc] initWithString:s];
            } else {
                NSData *d = [NSData dataWithBytes:data length:size];
                message = [[NSURLSessionWebSocketMessage alloc] initWithData:d];
            }
            return [(__bridge FirnRoom *)handle send:message];
        } @catch (NSException *exception) {
            return false;
        }
    }
}

void firn_room_close(void *handle) {
    @autoreleasepool {
        FirnRoom *room = (__bridge_transfer FirnRoom *)handle;
        @try {
            [room stop];
        } @catch (NSException *exception) {}
    }
}
