#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct Wa2VideoReader {
    AVAssetReader *reader;
    AVAssetReaderTrackOutput *output;
    uint32_t width;
    uint32_t height;
    double fps;
    double duration_sec;
} Wa2VideoReader;

Wa2VideoReader *wa2_video_open(
    const char *utf8_path,
    uint32_t *out_width,
    uint32_t *out_height,
    double *out_fps,
    double *out_duration_sec
) {
    if (!utf8_path) {
        return NULL;
    }
    @autoreleasepool {
        NSString *pathStr = [NSString stringWithUTF8String:utf8_path];
        if (!pathStr) {
            return NULL;
        }
        NSURL *url = [NSURL fileURLWithPath:pathStr];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
        if (!asset) {
            return NULL;
        }
        NSArray<AVAssetTrack *> *tracks = [asset tracksWithMediaType:AVMediaTypeVideo];
        if (!tracks || tracks.count == 0) {
            return NULL;
        }
        AVAssetTrack *videoTrack = tracks[0];
        NSError *err = nil;
        AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:&err];
        if (!reader || err) {
            if (reader) [reader release];
            return NULL;
        }

        NSDictionary *pixAttrs = @{
            (id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA),
        };
        AVAssetReaderTrackOutput *output =
            [[AVAssetReaderTrackOutput alloc] initWithTrack:videoTrack outputSettings:pixAttrs];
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

        CGSize nat = videoTrack.naturalSize;
        uint32_t w = (uint32_t)(nat.width > 0 ? nat.width : 1280);
        uint32_t h = (uint32_t)(nat.height > 0 ? nat.height : 720);
        double fps = videoTrack.nominalFrameRate > 1.0 ? (double)videoTrack.nominalFrameRate : 29.97;
        double dur = CMTimeGetSeconds(asset.duration);
        if (!(dur > 0.0)) {
            dur = 0.0;
        }

        Wa2VideoReader *ctx = (Wa2VideoReader *)calloc(1, sizeof(Wa2VideoReader));
        if (!ctx) {
            [output release];
            [reader release];
            return NULL;
        }
        ctx->reader = reader; // retained by alloc/init
        ctx->output = output; // retained by alloc/init
        ctx->width = w;
        ctx->height = h;
        ctx->fps = fps;
        ctx->duration_sec = dur;

        if (out_width) *out_width = w;
        if (out_height) *out_height = h;
        if (out_fps) *out_fps = fps;
        if (out_duration_sec) *out_duration_sec = dur;
        return ctx;
    }
}

// Returns: 1 = decoded BGRA8 frame, 0 = EOF, -1 = error
int32_t wa2_video_next_rgba_frame(
    Wa2VideoReader *ctx,
    uint8_t *dst_bgra,
    size_t dst_cap,
    double *out_pts_sec,
    uint32_t *out_w,
    uint32_t *out_h
) {
    if (!ctx || !ctx->reader || !ctx->output || !dst_bgra) {
        return -1;
    }
    @autoreleasepool {
        CMSampleBufferRef sample = [ctx->output copyNextSampleBuffer];
        if (!sample) {
            AVAssetReaderStatus st = ctx->reader.status;
            return (st == AVAssetReaderStatusCompleted) ? 0 : -1;
        }

        CMTime pts = CMSampleBufferGetPresentationTimeStamp(sample);
        double ptsSec = CMTIME_IS_VALID(pts) ? CMTimeGetSeconds(pts) : 0.0;
        if (out_pts_sec) *out_pts_sec = ptsSec;

        CVImageBufferRef img = CMSampleBufferGetImageBuffer(sample);
        if (!img) {
            CFRelease(sample);
            return -1;
        }

        if (CVPixelBufferLockBaseAddress(img, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) {
            CFRelease(sample);
            return -1;
        }
        uint32_t w = (uint32_t)CVPixelBufferGetWidth(img);
        uint32_t h = (uint32_t)CVPixelBufferGetHeight(img);
        size_t bpr = CVPixelBufferGetBytesPerRow(img);
        const uint8_t *src = (const uint8_t *)CVPixelBufferGetBaseAddress(img);

        if (out_w) *out_w = w;
        if (out_h) *out_h = h;

        size_t row_bytes = (size_t)w * 4;
        size_t needed = row_bytes * (size_t)h;
        if (!src || needed > dst_cap) {
            CVPixelBufferUnlockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
            CFRelease(sample);
            return -1;
        }

        // Fast native BGRA8 copy directly into Metal `Bgra8Unorm` upload buffer (zero CPU swizzle)
        if (bpr == row_bytes) {
            memcpy(dst_bgra, src, needed);
        } else {
            for (uint32_t y = 0; y < h; y++) {
                memcpy(dst_bgra + (size_t)y * row_bytes, src + (size_t)y * bpr, row_bytes);
            }
        }

        CVPixelBufferUnlockBaseAddress(img, kCVPixelBufferLock_ReadOnly);
        CFRelease(sample);
        return 1;
    }
}

void wa2_video_close(Wa2VideoReader *ctx) {
    if (!ctx) return;
    @autoreleasepool {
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
