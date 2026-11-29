#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <AudioToolbox/AudioToolbox.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct Wa2MovieAudioReader {
    AVAssetReader *reader;
    AVAssetReaderTrackOutput *output;
    CMSampleBufferRef cur_sample;
    CMBlockBufferRef cur_block;
    float *fallback_buf;
    const float *cur_ptr;
    size_t cur_frames_rem;
} Wa2MovieAudioReader;

Wa2MovieAudioReader *wa2_movie_audio_open(const char *utf8_path, uint32_t target_sample_rate) {
    if (!utf8_path || target_sample_rate < 8000) {
        return NULL;
    }
    @autoreleasepool {
        NSString *pathStr = [NSString stringWithUTF8String:utf8_path];
        if (!pathStr) return NULL;
        NSURL *url = [NSURL fileURLWithPath:pathStr];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        if (!asset) return NULL;

        NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeAudio];
        if (!tracks || tracks.count == 0) {
            return NULL;
        }
        AVAssetTrack *audioTrack = tracks[0];

        NSError *err = nil;
        AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:&err];
        if (!reader || err) {
            if (reader) [reader release];
            return NULL;
        }

        NSDictionary *settings = @{
            AVFormatIDKey : @(kAudioFormatLinearPCM),
            AVSampleRateKey : @(target_sample_rate),
            AVNumberOfChannelsKey : @(2),
            AVLinearPCMBitDepthKey : @(32),
            AVLinearPCMIsFloatKey : @YES,
            AVLinearPCMIsBigEndianKey : @NO,
            AVLinearPCMIsNonInterleaved : @NO,
        };
        AVAssetReaderTrackOutput *output =
            [[AVAssetReaderTrackOutput alloc] initWithTrack:audioTrack outputSettings:settings];
        if (!output) {
            [reader release];
            return NULL;
        }
        output.alwaysCopiesSampleData = NO;
        if (![reader canAddOutput:output]) {
            [output release];
            [reader release];
            return NULL;
        }
        [reader addOutput:output];
        if (![reader startReading]) {
            [output release];
            [reader release];
            return NULL;
        }

        Wa2MovieAudioReader *ctx = (Wa2MovieAudioReader *)calloc(1, sizeof(Wa2MovieAudioReader));
        if (!ctx) {
            [output release];
            [reader release];
            return NULL;
        }
        ctx->reader = reader;
        ctx->output = output;
        return ctx;
    }
}

static void release_current_sample(Wa2MovieAudioReader *ctx) {
    if (ctx->fallback_buf) {
        free(ctx->fallback_buf);
        ctx->fallback_buf = NULL;
    }
    if (ctx->cur_block) {
        CFRelease(ctx->cur_block);
        ctx->cur_block = NULL;
    }
    if (ctx->cur_sample) {
        CFRelease(ctx->cur_sample);
        ctx->cur_sample = NULL;
    }
    ctx->cur_ptr = NULL;
    ctx->cur_frames_rem = 0;
}

// Reads up to `max_frames` stereo float32 `[L, R]` pairs into `dst_interleaved_lr`.
// Returns: >0 = number of stereo frames written, 0 = EOF, -1 = error.
int32_t wa2_movie_audio_read_frames(
    Wa2MovieAudioReader *ctx,
    float *dst_interleaved_lr,
    size_t max_frames
) {
    if (!ctx || !ctx->reader || !ctx->output || !dst_interleaved_lr || max_frames == 0) {
        return -1;
    }
    @autoreleasepool {
        size_t written = 0;
        while (written < max_frames) {
            if (ctx->cur_frames_rem == 0) {
                release_current_sample(ctx);
                CMSampleBufferRef sample = [ctx->output copyNextSampleBuffer];
                if (!sample) {
                    if (written > 0) return (int32_t)written;
                    AVAssetReaderStatus st = ctx->reader.status;
                    return (st == AVAssetReaderStatusCompleted) ? 0 : -1;
                }
                CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample);
                if (!block) {
                    CFRelease(sample);
                    continue;
                }
                CFRetain(block);
                size_t total_len = 0;
                char *data_ptr = NULL;
                OSStatus status = CMBlockBufferGetDataPointer(block, 0, NULL, &total_len, &data_ptr);
                if (status != kCMBlockBufferNoErr || !data_ptr || total_len < 8) {
                    total_len = CMBlockBufferGetDataLength(block);
                    size_t frames_in_block = total_len / 8;
                    float *tmp = frames_in_block > 0 ? (float *)malloc(frames_in_block * 8) : NULL;
                    if (tmp && CMBlockBufferCopyDataBytes(block, 0, frames_in_block * 8, tmp) == kCMBlockBufferNoErr) {
                        CFRelease(block);
                        CFRelease(sample);
                        ctx->fallback_buf = tmp;
                        ctx->cur_ptr = tmp;
                        ctx->cur_frames_rem = frames_in_block;
                    } else {
                        if (tmp) free(tmp);
                        CFRelease(block);
                        CFRelease(sample);
                        continue;
                    }
                } else {
                    ctx->cur_sample = sample;
                    ctx->cur_block = block;
                    ctx->cur_ptr = (const float *)data_ptr;
                    ctx->cur_frames_rem = total_len / 8; // 2 channels * 4 bytes
                }
            }

            size_t take = ctx->cur_frames_rem;
            size_t space = max_frames - written;
            if (take > space) take = space;
            memcpy(dst_interleaved_lr + written * 2, ctx->cur_ptr, take * 8);
            ctx->cur_ptr += take * 2;
            ctx->cur_frames_rem -= take;
            written += take;
        }
        return (int32_t)written;
    }
}

void wa2_movie_audio_close(Wa2MovieAudioReader *ctx) {
    if (!ctx) return;
    @autoreleasepool {
        release_current_sample(ctx);
        if (ctx->reader) {
            if (ctx->reader.status == AVAssetReaderStatusReading) {
                [ctx->reader cancelReading];
            }
            [ctx->reader release];
            ctx->reader = nil;
        }
        if (ctx->output) {
            [ctx->output release];
            ctx->output = nil;
        }
    }
    free(ctx);
}
