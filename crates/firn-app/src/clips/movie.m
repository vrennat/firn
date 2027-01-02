// The writer and its pixel buffer pool live only on the movie worker.
// Every call drains temporary objects, including on hosts without a run loop.
#import <AVFoundation/AVFoundation.h>

static const uint32_t audioRate = 48000;

@interface FirnMovie : NSObject
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInput *track;
@property(nonatomic, strong) AVAssetWriterInput *audio;
@property(nonatomic, strong) AVAudioFormat *pcm;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *pixels;
@property(nonatomic) int32_t rate;
@property(nonatomic) int64_t count;
@property(nonatomic) size_t width;
@property(nonatomic) size_t height;
@end

@implementation FirnMovie
@end

static void *openMovie(const char *path, uint32_t w, uint32_t h, uint32_t fps) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        AVAssetWriter *writer = [AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:NULL];
        if (!writer) return NULL;
        NSDictionary *settings = @{
            AVVideoCodecKey: AVVideoCodecTypeH264,
            AVVideoWidthKey: @(w), AVVideoHeightKey: @(h),
            AVVideoCompressionPropertiesKey: @{
                // A fifth of a bit per pixel per frame, up to 24 Mbps at 1080p60.
                AVVideoAverageBitRateKey: @(MIN(24000000u, MAX(6000000u, w * h * fps / 5))),
                AVVideoExpectedSourceFrameRateKey: @(fps),
                AVVideoMaxKeyFrameIntervalKey: @(fps * 2),
            },
        };
        AVAssetWriterInput *track = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo
                                                                       outputSettings:settings];
        if (!track || ![writer canAddInput:track]) return NULL;
        // We push both inputs in lockstep. Offline interleaving can hold one
        // input until the other has advanced several frames. Ask for push
        // readiness, still waiting for both and using only our explicit clock.
        track.expectsMediaDataInRealTime = YES;
        [writer addInput:track];
        AVAudioFormat *pcm = [[AVAudioFormat alloc] initWithCommonFormat:AVAudioPCMFormatInt16
            sampleRate:audioRate channels:2 interleaved:YES];
        if (!pcm) return NULL;
        NSDictionary *aac = @{
            AVFormatIDKey: @(kAudioFormatMPEG4AAC), AVSampleRateKey: @(audioRate),
            AVNumberOfChannelsKey: @2, AVEncoderBitRateKey: @160000,
        };
        AVAssetWriterInput *audio = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio
            outputSettings:aac sourceFormatHint:pcm.formatDescription];
        if (!audio || ![writer canAddInput:audio]) return NULL;
        audio.expectsMediaDataInRealTime = YES;
        [writer addInput:audio];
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
        movie.audio = audio;
        movie.pcm = pcm;
        movie.pixels = pixels;
        movie.rate = (int32_t)fps;
        movie.width = w;
        movie.height = h;
        return (__bridge_retained void *)movie;
    }
}

// The writer can retain a sample after returning to Rust. Give Core Media
// its own copy of exactly one exposure of stereo PCM.
static bool writeAudio(FirnMovie *movie, const int16_t *pcm, size_t count, CMTime time) {
    size_t bytes = count * sizeof(*pcm);
    CMBlockBufferRef data = NULL;
    if (CMBlockBufferCreateWithMemoryBlock(NULL, NULL, bytes, NULL, NULL, 0, bytes,
                                         kCMBlockBufferAssureMemoryNowFlag, &data)) return false;
    CMSampleBufferRef sample = NULL;
    @try {
        if (CMBlockBufferReplaceDataBytes(pcm, data, 0, bytes)) return false;
        if (CMAudioSampleBufferCreateReadyWithPacketDescriptions(NULL, data,
            movie.pcm.formatDescription, count / 2, time, NULL, &sample)) return false;
        return [movie.audio appendSampleBuffer:sample];
    } @finally {
        if (sample) CFRelease(sample);
        CFRelease(data);
    }
}

static bool writeFrame(void *handle, const uint8_t *rgba, size_t length,
                       const int16_t *pcm, size_t count) {
    @autoreleasepool {
        FirnMovie *movie = (__bridge FirnMovie *)handle;
        size_t w = movie.width, h = movie.height;
        if (length != 4 * w * h || count != 2 * (audioRate / movie.rate) ||
            movie.count >= 60 * movie.rate) return false;
        double deadline = NSProcessInfo.processInfo.systemUptime + 4;
        while (!movie.track.readyForMoreMediaData || !movie.audio.readyForMoreMediaData) {
            if (movie.writer.status != AVAssetWriterStatusWriting ||
                NSProcessInfo.processInfo.systemUptime >= deadline) return false;
            [NSThread sleepForTimeInterval:0.002];
        }
        CVPixelBufferPoolRef pool = movie.pixels.pixelBufferPool;
        CVPixelBufferRef frame = NULL;
        if (!pool || CVPixelBufferPoolCreatePixelBuffer(NULL, pool, &frame) != kCVReturnSuccess)
            return false;
        bool ok;
        @try {
            if (CVPixelBufferLockBaseAddress(frame, 0) != kCVReturnSuccess) return false;
            size_t stride = CVPixelBufferGetBytesPerRow(frame);
            uint8_t *base = CVPixelBufferGetBaseAddress(frame);
            bool valid = base && stride >= w * 4 && CVPixelBufferGetHeight(frame) == h;
            if (valid) {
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
            // The renderer supplies sRGB pixels. Propagate the transfer curve
            // and the HD matrix so players needn't guess how to decode the colour.
            CVBufferSetAttachment(frame, kCVImageBufferColorPrimariesKey,
                                  kCVImageBufferColorPrimaries_ITU_R_709_2,
                                  kCVAttachmentMode_ShouldPropagate);
            CVBufferSetAttachment(frame, kCVImageBufferTransferFunctionKey,
                                  kCVImageBufferTransferFunction_sRGB,
                                  kCVAttachmentMode_ShouldPropagate);
            CVBufferSetAttachment(frame, kCVImageBufferYCbCrMatrixKey,
                                  kCVImageBufferYCbCrMatrix_ITU_R_709_2,
                                  kCVAttachmentMode_ShouldPropagate);
            CMTime time = CMTimeMake(movie.count, movie.rate);
            ok = valid && [movie.pixels appendPixelBuffer:frame withPresentationTime:time]
                       && writeAudio(movie, pcm, count, time);
        } @finally {
            CVPixelBufferRelease(frame);
        }
        if (ok) movie.count++;
        return ok;
    }
}

// Consumes the retained object on finish or cancellation.
static bool closeMovie(void *handle, bool finish) {
    @autoreleasepool {
        FirnMovie *movie = (__bridge_transfer FirnMovie *)handle;
        if (!finish || !movie.count || movie.writer.status != AVAssetWriterStatusWriting) {
            if (movie.writer.status == AVAssetWriterStatusWriting) [movie.writer cancelWriting];
            return false;
        }
        [movie.track markAsFinished];
        [movie.audio markAsFinished];
        [movie.writer endSessionAtSourceTime:CMTimeMake(movie.count, movie.rate)];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        [movie.writer finishWritingWithCompletionHandler:^{ dispatch_semaphore_signal(done); }];
        // Never cancel or unlink the staging file during finish. The UI
        // times out independently and only the UI can publish a result.
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
        return movie.writer.status == AVAssetWriterStatusCompleted;
    }
}

// No Objective-C exception may unwind through the Rust call site.
void *firn_movie_open(const char *path, uint32_t w, uint32_t h, uint32_t fps) {
    if (!path || path[0] != '/' || w < 2 || w > 1920 || h < 2 || h > 1080 ||
        w % 2 || h % 2 || (fps != 30 && fps != 60)) return NULL;
    @try {
        return openMovie(path, w, h, fps);
    } @catch (NSException *exception) {
        return NULL;
    }
}

bool firn_movie_frame(void *handle, const uint8_t *rgba, size_t length,
                      const int16_t *pcm, size_t count) {
    if (!handle || !rgba || !pcm) return false;
    @try {
        return writeFrame(handle, rgba, length, pcm, count);
    } @catch (NSException *exception) {
        return false;
    }
}

bool firn_movie_close(void *handle, bool finish) {
    if (!handle) return false;
    @try {
        return closeMovie(handle, finish);
    } @catch (NSException *exception) {
        return false;
    }
}
