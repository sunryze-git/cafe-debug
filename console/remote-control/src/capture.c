/* A frame is taken where the program hands it to the display: GX2CopyColorBufferToScanBuffer, or
 * GX2MarkScanBufferCopied for a program that draws into the scan buffer itself, or
 * OSScreenFlipBuffersEx. The copy runs on the program's own graphics thread. */
#include "capture.h"

#include <string.h>

#include <coreinit/atomic.h>
#include <coreinit/cache.h>
#include <coreinit/screen.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <gx2/display.h>
#include <gx2/event.h>
#include <gx2/mem.h>
#include <gx2/surface.h>
#include <gx2/swap.h>
#include <memory/mappedmemory.h>
#include <wups.h>

#include "wire.h"

#define POLL_MS 2
#define SURFACE_FORMAT_SRGB 0x400
#define OSSCREEN_TV_WIDTH 1280
#define OSSCREEN_TV_HEIGHT 720
#define OSSCREEN_GAMEPAD_WIDTH 854
#define OSSCREEN_GAMEPAD_HEIGHT 480

enum {
	STATE_IDLE,
	STATE_WANTED,
	STATE_COPYING,
	STATE_ABANDONED,
	STATE_READY,
	STATE_FAILED,
	STATE_PREPARING,
};

volatile uint32_t capture_frames[SCREEN_COUNT];
static volatile uint32_t state = STATE_IDLE;
static volatile uint32_t wanted_screen;
static Capture result;
static GX2SurfaceFormat scan_formats[SCREEN_COUNT];
static GX2ColorBuffer scan_buffers[SCREEN_COUNT];
static uint32_t *osscreen_buffers[SCREEN_COUNT];

static bool move_state (uint32_t from, uint32_t to)
{
	return OSCompareAndSwapAtomic (&state, from, to);
}

static bool claim (uint32_t screen)
{
	return state == STATE_WANTED && wanted_screen == screen && move_state (STATE_WANTED, STATE_COPYING);
}

static void finish (bool copied, Capture *produced)
{
	if (copied)
		result = *produced;
	OSMemoryBarrier ();
	if (!move_state (STATE_COPYING, copied ? STATE_READY : STATE_FAILED)) {
		/* The waiter left while the render hook owned this copy. Keep the allocation private to
		 * the producer until it is safe to retire it; no later request can reuse this state. */
		if (copied)
			capture_free (produced);
		move_state (STATE_ABANDONED, STATE_IDLE);
	}
}

uint32_t capture_take (uint32_t screen, uint32_t timeout_ms, const volatile bool *stop, Capture *capture)
{
	if (!move_state (STATE_IDLE, STATE_PREPARING))
		return CAPTURE_NO_FRAME;
	wanted_screen = screen;
	OSMemoryBarrier ();
	state = STATE_WANTED;
	OSTime end = OSGetTime () + OSMillisecondsToTicks (timeout_ms);
	while (state == STATE_WANTED || state == STATE_COPYING) {
		if (*stop || OSGetTime () > end) {
			if (move_state (STATE_WANTED, STATE_IDLE) || move_state (STATE_COPYING, STATE_ABANDONED))
				return CAPTURE_NO_FRAME;
		}
		OSSleepTicks (OSMillisecondsToTicks (POLL_MS));
	}
	bool copied = state == STATE_READY;
	OSMemoryBarrier ();
	if (!copied) {
		move_state (STATE_FAILED, STATE_IDLE);
		return CAPTURE_NO_MEMORY;
	}
	*capture = result;
	DCInvalidateRange (capture->pixels, capture->pitch * capture->height * 4);
	move_state (STATE_READY, STATE_IDLE);
	return CAPTURE_OK;
}

void capture_free (Capture *capture)
{
	if (capture->pixels)
		MEMFreeToMappedMemory (capture->pixels);
	memset (capture, 0, sizeof *capture);
}

void capture_reset (void)
{
	/* The server has stopped. A suspended producer may still own a copy. */
	if (move_state (STATE_READY, STATE_IDLE))
		capture_free (&result);
	move_state (STATE_COPYING, STATE_ABANDONED);
	move_state (STATE_WANTED, STATE_IDLE);
	move_state (STATE_FAILED, STATE_IDLE);
	for (uint32_t screen = 0; screen < SCREEN_COUNT; screen++) {
		capture_frames[screen] = 0;
		osscreen_buffers[screen] = NULL;
		scan_formats[screen] = GX2_SURFACE_FORMAT_UNORM_R8_G8_B8_A8;
	}
	memset (scan_buffers, 0, sizeof scan_buffers);
}

static bool allocate_surface (GX2Surface *surface)
{
	GX2CalcSurfaceSizeAndAlignment (surface);
	surface->image = MEMAllocFromMappedMemoryForGX2Ex (surface->imageSize, surface->alignment);
	if (!surface->image)
		return false;
	GX2Invalidate (GX2_INVALIDATE_MODE_CPU, surface->image, surface->imageSize);
	return true;
}

static bool copy_color_buffer (const GX2ColorBuffer *source, uint32_t screen, Capture *capture)
{
	GX2Surface linear = {
		.dim = GX2_SURFACE_DIM_TEXTURE_2D,
		.width = source->surface.width,
		.height = source->surface.height,
		.depth = 1,
		.mipLevels = 1,
		.format = GX2_SURFACE_FORMAT_UNORM_R8_G8_B8_A8,
		.aa = GX2_AA_MODE1X,
		.use = GX2_SURFACE_USE_COLOR_BUFFER | GX2_SURFACE_USE_TEXTURE,
		.tileMode = GX2_TILE_MODE_LINEAR_ALIGNED,
	};
	GX2Surface resolved = source->surface;
	bool multisampled = source->surface.aa != GX2_AA_MODE1X;
	if (!allocate_surface (&linear))
		return false;
	if (multisampled) {
		resolved.aa = GX2_AA_MODE1X;
		if (!allocate_surface (&resolved)) {
			MEMFreeToMappedMemory (linear.image);
			return false;
		}
		GX2ResolveAAColorBuffer (source, &resolved, 0, 0);
		GX2CopySurface (&resolved, 0, 0, &linear, 0, 0);
	} else {
		GX2CopySurface (&source->surface, source->viewMip, source->viewFirstSlice, &linear, 0, 0);
	}
	GX2Invalidate (GX2_INVALIDATE_MODE_COLOR_BUFFER, linear.image, linear.imageSize);
	GX2DrawDone ();
	if (multisampled)
		MEMFreeToMappedMemory (resolved.image);
	*capture = (Capture) { linear.image, linear.width, linear.height, linear.pitch,
			       scan_formats[screen] & SURFACE_FORMAT_SRGB };
	return true;
}

static bool screen_of (GX2ScanTarget target, uint32_t *screen)
{
	*screen = target == GX2_SCAN_TARGET_TV ? SCREEN_INDEX_TV : SCREEN_INDEX_GAMEPAD;
	return target == GX2_SCAN_TARGET_TV || target == GX2_SCAN_TARGET_DRC;
}

static void frame_drawn (const GX2ColorBuffer *buffer, GX2ScanTarget target)
{
	uint32_t screen;
	if (!screen_of (target, &screen))
		return;
	capture_frames[screen]++;
	if (buffer && buffer->surface.image && claim (screen)) {
		Capture produced = { 0 };
		finish (copy_color_buffer (buffer, screen, &produced), &produced);
	}
}

DECL_FUNCTION (void, GX2CopyColorBufferToScanBuffer, const GX2ColorBuffer *buffer, GX2ScanTarget target)
{
	frame_drawn (buffer, target);
	real_GX2CopyColorBufferToScanBuffer (buffer, target);
}

DECL_FUNCTION (void, GX2GetCurrentScanBuffer, GX2ScanTarget target, GX2ColorBuffer *buffer)
{
	real_GX2GetCurrentScanBuffer (target, buffer);
	uint32_t screen;
	if (buffer && screen_of (target, &screen))
		scan_buffers[screen] = *buffer;
}

DECL_FUNCTION (void, GX2MarkScanBufferCopied, GX2ScanTarget target)
{
	uint32_t screen;
	if (screen_of (target, &screen))
		frame_drawn (&scan_buffers[screen], target);
	real_GX2MarkScanBufferCopied (target);
}

DECL_FUNCTION (void, GX2SetTVBuffer, void *buffer, uint32_t size, GX2TVRenderMode mode, GX2SurfaceFormat format,
	       GX2BufferingMode buffering)
{
	scan_formats[SCREEN_INDEX_TV] = format;
	real_GX2SetTVBuffer (buffer, size, mode, format, buffering);
}

DECL_FUNCTION (void, GX2SetDRCBuffer, void *buffer, uint32_t size, GX2DrcRenderMode mode, GX2SurfaceFormat format,
	       GX2BufferingMode buffering)
{
	scan_formats[SCREEN_INDEX_GAMEPAD] = format;
	real_GX2SetDRCBuffer (buffer, size, mode, format, buffering);
}

/* OSScreen draws into one of two buffers and does not say which. Drawing one pixel shows it; the pixel is put
 * back before anyone sees it. */
static uint32_t *osscreen_back_buffer (OSScreenID id, uint32_t *first, uint32_t *second)
{
	uint32_t before_first = *first, before_second = *second;
	uint32_t color = 0;
	while ((color ^ before_first) >> 8 == 0 || (color ^ before_second) >> 8 == 0)
		color += 0x01000000;
	OSScreenPutPixelEx (id, 0, 0, color);
	bool first_changed = *first != before_first;
	*first = before_first;
	*second = before_second;
	return first_changed ? first : second;
}

static bool copy_osscreen (OSScreenID id, uint32_t *buffers, Capture *capture)
{
	uint32_t width = id == SCREEN_TV ? OSSCREEN_TV_WIDTH : OSSCREEN_GAMEPAD_WIDTH;
	uint32_t height = id == SCREEN_TV ? OSSCREEN_TV_HEIGHT : OSSCREEN_GAMEPAD_HEIGHT;
	uint32_t pixels = OSScreenGetBufferSizeEx (id) / 2 / 4;
	uint32_t pitch = pixels / height;
	uint32_t *copy = pitch >= width ? MEMAllocFromMappedMemoryEx (pixels * 4, 0x40) : NULL;
	if (!copy)
		return false;
	memcpy (copy, osscreen_back_buffer (id, buffers, buffers + pixels), pixels * 4);
	DCFlushRange (copy, pixels * 4);
	*capture = (Capture) { copy, width, height, pitch, false };
	return true;
}

DECL_FUNCTION (void, OSScreenSetBufferEx, OSScreenID id, void *buffer)
{
	if (id == SCREEN_TV || id == SCREEN_DRC)
		osscreen_buffers[id] = buffer;
	real_OSScreenSetBufferEx (id, buffer);
}

DECL_FUNCTION (void, OSScreenFlipBuffersEx, OSScreenID id)
{
	if (id == SCREEN_TV || id == SCREEN_DRC) {
		capture_frames[id]++;
		if (osscreen_buffers[id] && claim (id)) {
			Capture produced = { 0 };
			finish (copy_osscreen (id, osscreen_buffers[id], &produced), &produced);
		}
	}
	real_OSScreenFlipBuffersEx (id);
}

WUPS_MUST_REPLACE (GX2CopyColorBufferToScanBuffer, WUPS_LOADER_LIBRARY_GX2, GX2CopyColorBufferToScanBuffer);
WUPS_MUST_REPLACE (GX2GetCurrentScanBuffer, WUPS_LOADER_LIBRARY_GX2, GX2GetCurrentScanBuffer);
WUPS_MUST_REPLACE (GX2MarkScanBufferCopied, WUPS_LOADER_LIBRARY_GX2, GX2MarkScanBufferCopied);
WUPS_MUST_REPLACE (GX2SetTVBuffer, WUPS_LOADER_LIBRARY_GX2, GX2SetTVBuffer);
WUPS_MUST_REPLACE (GX2SetDRCBuffer, WUPS_LOADER_LIBRARY_GX2, GX2SetDRCBuffer);
WUPS_MUST_REPLACE (OSScreenSetBufferEx, WUPS_LOADER_LIBRARY_COREINIT, OSScreenSetBufferEx);
WUPS_MUST_REPLACE (OSScreenFlipBuffersEx, WUPS_LOADER_LIBRARY_COREINIT, OSScreenFlipBuffersEx);
