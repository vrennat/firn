// The writer and its pixel buffer pool live only on the movie worker.
// Every call drains temporary objects, including on hosts without a run loop.
#import <AVFoundation/AVFoundation.h>

@interface FirnMovie : NSObject
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInput *track;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *pixels;
@property(nonatomic) int32_t rate;
@property(nonatomic) int64_t count;
@property(nonatomic) size_t width;
@property(nonatomic) size_t height;
@end

@implementation FirnMovie
@end

void *firn_movie_open(const char *path, uint32_t w, uint32_t h, uint32_t fps) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        AVAssetWriter *writer = [AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:nil];
        if (!writer) return NULL;
        NSDictionary *settings = @{
            AVVideoCodecKey: AVVideoCodecTypeH264,
            AVVideoWidthKey: @(w), AVVideoHeightKey: @(h),
            AVVideoCompressionPropertiesKey: @{
                AVVideoAverageBitRateKey: @6000000,
                AVVideoExpectedSourceFrameRateKey: @(fps),
                AVVideoMaxKeyFrameIntervalKey: @(fps * 2),
            },
        };
        AVAssetWriterInput *track = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
                                                                       outputSettings:settings];
        if (!track || ![writer canAddInput:track]) return NULL;
        track.expectsMediaDataInRealTime = NO;
        [writer addInput:track];
        NSDictionary *attrs = @{
            (__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
            (__bridge NSString *)kCVPixelBufferWidthKey: @(w),
            (__bridge NSString *)kCVPixelBufferHeightKey: @(h),
            (__bridge NSString *)kCVPixelBufferIOSurfacePropertiesKey: @{},
        };
        AVAssetWriterInputPixelBufferAdaptor *pixels =
            [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:track
                                                                             sourcePixelBufferAttributes:attrs];
        writer.shouldOptimizeForNetworkUse = YES;
        if (!pixels || ![writer startWriting]) return NULL;
        [writer startSessionAtSourceTime:kCMTimeZero];
        FirnMovie *movie = [FirnMovie new];
        movie.writer = writer;
        movie.track = track;
        movie.pixels = pixels;
        movie.rate = (int32_t)fps;
        movie.width = w;
        movie.height = h;
        return (__bridge_retained void *)movie;
    }
}

bool firn_movie_frame(void *handle, const uint8_t *rgba, size_t length) {
    @autoreleasepool {
        FirnMovie *movie = (__bridge FirnMovie *)handle;
        if (length != 4 * movie.width * movie.height) return false;
        double deadline = NSProcessInfo.processInfo.systemUptime + 4;
        while (!movie.track.readyForMoreMediaData) {
            if (movie.writer.status != AVAssetWriterStatusWriting ||
                NSProcessInfo.processInfo.systemUptime >= deadline) return false;
            [NSThread sleepForTimeInterval:0.002];
        }
        CVPixelBufferPoolRef pool = movie.pixels.pixelBufferPool;
        CVPixelBufferRef frame = NULL;
        if (!pool || CVPixelBufferPoolCreatePixelBuffer(NULL, pool, &frame) != kCVReturnSuccess)
            return false;
        if (CVPixelBufferLockBaseAddress(frame, 0) != kCVReturnSuccess) {
            CVPixelBufferRelease(frame);
            return false;
        }
        size_t stride = CVPixelBufferGetBytesPerRow(frame);
        uint8_t *base = CVPixelBufferGetBaseAddress(frame);
        bool valid = base && stride >= movie.width * 4 && CVPixelBufferGetHeight(frame) == movie.height;
        if (valid) {
            size_t w = movie.width, h = movie.height;
            for (size_t y = 0; y < h; ++y) {
                uint8_t *dst = base + stride * y;
                for (size_t x = 0; x < w; ++x, dst += 4, rgba += 4) {
                    dst[0] = rgba[2];
                    dst[1] = rgba[1];
                    dst[2] = rgba[0];
                    dst[3] = 255;
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(frame, 0);
        CMTime time = CMTimeMake(movie.count, movie.rate);
        bool ok = valid && [movie.pixels appendPixelBuffer:frame withPresentationTime:time];
        CVPixelBufferRelease(frame);
        if (ok) movie.count++;
        return ok;
    }
}

// Consumes the retained object on finish or cancellation.
bool firn_movie_close(void *handle, bool finish) {
    @autoreleasepool {
        FirnMovie *movie = (__bridge_transfer FirnMovie *)handle;
        if (!finish || !movie.count || movie.writer.status != AVAssetWriterStatusWriting) {
            if (movie.writer.status == AVAssetWriterStatusWriting) [movie.writer cancelWriting];
            return false;
        }
        [movie.track markAsFinished];
        [movie.writer endSessionAtSourceTime:CMTimeMake(movie.count, movie.rate)];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [movie.writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC))) {
            [movie.writer cancelWriting];
            return false;
        }
        return movie.writer.status == AVAssetWriterStatusCompleted;
    }
}
