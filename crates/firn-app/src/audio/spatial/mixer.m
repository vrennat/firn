// Apple's spatial mixer as a synchronous effect. CPAL still owns the device,
// its sample clock and route changes. No capture, motion data or device names.
#import <AudioToolbox/AudioToolbox.h>
#import <CoreAudio/CoreAudio.h>
#include <stdlib.h>
#include <string.h>

enum { Sources = 8, Frames = 256 };

// Called only by the preparation thread. A transport (including Bluetooth)
// can lead to speakers. Require one unambiguous headphone output instead.
static UInt32 property(AudioObjectID object, AudioObjectPropertySelector key,
                       AudioObjectPropertyScope scope) {
    AudioObjectPropertyAddress address = {key, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(UInt32), value = 0;
    if (AudioObjectGetPropertyData(object, &address, 0, NULL, &size, &value) ||
        size != sizeof(value)) return 0;
    return value;
}

bool firn_space_headphones(void) {
    AudioDeviceID device = property(kAudioObjectSystemObject,
        kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal);
    if (!device) return false;
    AudioObjectPropertyAddress streams = {kAudioDevicePropertyStreams,
        kAudioDevicePropertyScopeOutput, kAudioObjectPropertyElementMain};
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &streams, 0, NULL, &size) ||
        size != sizeof(AudioStreamID)) return false;
    AudioStreamID stream = property(device, streams.mSelector, streams.mScope);
    return stream && property(stream, kAudioStreamPropertyTerminalType,
        kAudioObjectPropertyScopeGlobal) == kAudioStreamTerminalTypeHeadphones;
}

typedef struct {
    AudioUnit unit;
    double clock;
    const float (*input)[Frames];
    UInt32 frames;
    UInt32 read[Sources];
    float azimuth[Sources];
} Mountain;

// The mixer pulls mono buses during AudioUnitRender. It must never read
// outside this block, including on a short final slice from the device.
static OSStatus source(void *context, AudioUnitRenderActionFlags *flags,
                       const AudioTimeStamp *time, UInt32 bus, UInt32 n,
                       AudioBufferList *buffers) {
    (void)flags;
    (void)time;
    Mountain *m = context;
    if (!m->input || bus >= Sources || n > m->frames - m->read[bus] ||
        !buffers || buffers->mNumberBuffers != 1) return kAudio_ParamError;
    AudioBuffer *b = &buffers->mBuffers[0];
    if (!b->mData || b->mDataByteSize < n * sizeof(float)) return kAudio_ParamError;
    memcpy(b->mData, m->input[bus] + m->read[bus], n * sizeof(float));
    b->mDataByteSize = n * sizeof(float);
    m->read[bus] += n;
    return noErr;
}

void firn_space_drop(Mountain *m) {
    if (m->unit) {
        AudioUnitUninitialize(m->unit);
        AudioComponentInstanceDispose(m->unit);
    }
    free(m);
}

static OSStatus set(AudioUnit unit, UInt32 bus, AudioUnitParameterID key, float value) {
    return AudioUnitSetParameter(unit, key, kAudioUnitScope_Input, bus, value, 0);
}

OSStatus firn_space_mix(Mountain *m, UInt32 n, const float input[][Frames],
                        const float *azimuth, float output[][Frames]) {
    if (n == 0 || n > Frames) return kAudio_ParamError;
    for (UInt32 i = 0; i < Sources; i++) {
        if (m->azimuth[i] == azimuth[i]) continue;
        OSStatus err = set(m->unit, i, kSpatialMixerParam_Azimuth, azimuth[i]);
        if (err) return err;
        m->azimuth[i] = azimuth[i];
    }
    struct { UInt32 count; AudioBuffer stereo[2]; } buffers = {
        2, {{1, n * sizeof(float), output[0]}, {1, n * sizeof(float), output[1]}}
    };
    AudioTimeStamp time = {.mFlags = kAudioTimeStampSampleTimeValid, .mSampleTime = m->clock};
    m->frames = n;
    memset(m->read, 0, sizeof(m->read));
    m->input = input;
    OSStatus err = AudioUnitRender(m->unit, NULL, &time, 0, n, (AudioBufferList *)&buffers);
    m->input = NULL;
    m->clock += n;
    return err;
}

// Configure and prime on a worker, never inside an output callback.
Mountain *firn_space_new(double rate, UInt32 channels, UInt32 stride) {
    if (channels != Sources || stride != Frames || !(rate > 0)) return NULL;
    AudioComponentDescription desc = {
        kAudioUnitType_Mixer, kAudioUnitSubType_SpatialMixer, kAudioUnitManufacturer_Apple, 0, 0
    };
    AudioComponent component = AudioComponentFindNext(NULL, &desc);
    if (!component) return NULL;
    Mountain *m = calloc(1, sizeof(*m));
    if (!m) return NULL;
    if (AudioComponentInstanceNew(component, &m->unit)) goto unavailable;

    AudioStreamBasicDescription format = {
        .mSampleRate = rate, .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagsNativeFloatPacked | kAudioFormatFlagIsNonInterleaved,
        .mBytesPerPacket = sizeof(float), .mFramesPerPacket = 1,
        .mBytesPerFrame = sizeof(float), .mChannelsPerFrame = 2, .mBitsPerChannel = 32
    };
    UInt32 count = Sources, frames = Frames, none = 0, phones = kSpatialMixerOutputType_Headphones;
    UInt32 algorithm = kSpatializationAlgorithm_UseOutputType;
    AURenderCallbackStruct callback = {source, m};
#define CONFIG(prop, scope, bus, value) \
    if (AudioUnitSetProperty(m->unit, kAudioUnitProperty_##prop, kAudioUnitScope_##scope, \
                             bus, &(value), sizeof(value))) goto unavailable
    CONFIG(MaximumFramesPerSlice, Global, 0, frames);
    CONFIG(ElementCount, Input, 0, count);
    CONFIG(UsesInternalReverb, Global, 0, none);
    CONFIG(StreamFormat, Output, 0, format);
    CONFIG(SpatialMixerOutputType, Global, 0, phones);
    format.mChannelsPerFrame = 1;
    // Snow contact, nearby skiers, wind at the ears, trees and lifts.
    const float height[] = {-52, -52, -14, -14, 0, 0, 24, 24};
    for (UInt32 i = 0; i < Sources; i++) {
        CONFIG(StreamFormat, Input, i, format);
        CONFIG(SpatializationAlgorithm, Input, i, algorithm);
        CONFIG(SetRenderCallback, Input, i, callback);
        if (set(m->unit, i, kSpatialMixerParam_Elevation, height[i]) ||
            set(m->unit, i, kSpatialMixerParam_Distance, 1) ||
            set(m->unit, i, kSpatialMixerParam_ReverbBlend, 0)) goto unavailable;
    }
#undef CONFIG
    if (AudioUnitInitialize(m->unit)) goto unavailable;
    float silence[Sources][Frames] = {0}, warm[2][Frames];
    const float initial[Sources] = {-38, 38, -90, 90, -58, 58, -116, 116};
    if (firn_space_mix(m, Frames, silence, initial, warm)) goto unavailable;
    return m;

unavailable:
    firn_space_drop(m);
    return NULL;
}
