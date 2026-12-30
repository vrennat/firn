// AudioToolbox reads only through these callbacks. The importer owns the bytes
// until both the converter and its underlying AudioFile have been closed.
#import <AudioToolbox/AudioToolbox.h>

typedef struct {
    const uint8_t *bytes;
    size_t length;
    AudioFileID file;
    ExtAudioFileRef reader;
    UInt32 channels;
} Source;

static SInt64 sizeOfSource(void *context) {
    return ((Source *)context)->length;
}

static OSStatus readSource(void *context, SInt64 position, UInt32 count,
                           void *buffer, UInt32 *actual) {
    Source *s = context;
    *actual = 0;
    if (position < 0) return kAudioFilePositionError;
    if (!count || (size_t)position >= s->length) return noErr;
    size_t available = s->length - (size_t)position;
    if (count > available) count = (UInt32)available;
    memcpy(buffer, s->bytes + position, count);
    *actual = count;
    return noErr;
}

void firn_aac_close(Source *s) {
    if (s->reader) ExtAudioFileDispose(s->reader);
    if (s->file) AudioFileClose(s->file);
    free(s);
}

Source *firn_aac_open(const uint8_t *bytes, size_t length, uint32_t *rate, uint32_t *channels) {
    Source *s = calloc(1, sizeof(*s));
    if (!s) return NULL;
    s->bytes = bytes;
    s->length = length;
    AudioStreamBasicDescription format = {0};
    UInt32 size = sizeof(format);
    if (AudioFileOpenWithCallbacks(s, readSource, NULL, sizeOfSource, NULL,
                                   kAudioFileM4AType, &s->file) ||
        ExtAudioFileWrapAudioFileID(s->file, false, &s->reader) ||
        ExtAudioFileGetProperty(s->reader, kExtAudioFileProperty_FileDataFormat, &size, &format) ||
        size != sizeof(format) ||
        (format.mFormatID != kAudioFormatMPEG4AAC && format.mFormatID != kAudioFormatMPEG4AAC_HE &&
         format.mFormatID != kAudioFormatMPEG4AAC_HE_V2) ||
        !(format.mSampleRate >= 8000 && format.mSampleRate <= 48000) ||
        format.mSampleRate != (UInt32)format.mSampleRate ||
        format.mChannelsPerFrame < 1 || format.mChannelsPerFrame > 2) {
        firn_aac_close(s);
        return NULL;
    }
    *rate = (UInt32)format.mSampleRate;
    *channels = s->channels = format.mChannelsPerFrame;
    AudioStreamBasicDescription pcm = {
        .mSampleRate = *rate, .mChannelsPerFrame = s->channels,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
        .mBitsPerChannel = 16, .mFramesPerPacket = 1,
        .mBytesPerFrame = 2 * s->channels, .mBytesPerPacket = 2 * s->channels,
    };
    if (ExtAudioFileSetProperty(s->reader, kExtAudioFileProperty_ClientDataFormat,
                                sizeof(pcm), &pcm)) {
        firn_aac_close(s);
        return NULL;
    }
    return s;
}

// Return decoded byte count, zero at EOF, or -1 on a decoding error.
int32_t firn_aac_read(Source *s, int16_t *samples, uint32_t capacity) {
    AudioBufferList list = {1, {{s->channels, capacity, samples}}};
    UInt32 stride = 2 * s->channels;
    UInt32 frames = capacity / stride;
    if (ExtAudioFileRead(s->reader, &frames, &list) || frames > capacity / stride ||
        (frames && frames * stride != list.mBuffers[0].mDataByteSize)) return -1;
    return (int32_t)(frames * stride);
}
