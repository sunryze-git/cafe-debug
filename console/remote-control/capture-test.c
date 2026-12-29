/* Host regression for a timed out, already claimed screenshot. Build with WUT headers and
 * -ffunction-sections -Wl,--gc-sections so unused GX2 hook sections are discarded. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

#include "src/capture.c"

static uint32_t freed;
static OSTime now;
static bool stop, stop_on_claim;

BOOL OSCompareAndSwapAtomic (volatile uint32_t *ptr, uint32_t compare, uint32_t value)
{
	return __sync_bool_compare_and_swap (ptr, compare, value);
}

void OSMemoryBarrier (void) { __sync_synchronize (); }
OSTime OSGetTime (void) { return now; }
OSSystemInfo *OSGetSystemInfo (void)
{
	static OSSystemInfo info = { .busClockSpeed = 4000 };
	return &info;
}
void OSSleepTicks (OSTime ticks)
{
	now += ticks;
	assert (now < 100);
	if (claim (SCREEN_INDEX_TV) && stop_on_claim)
		stop = true;
}
void DCInvalidateRange (void *address, uint32_t size)
{
	(void) address;
	(void) size;
}
static void free_mapped (void *address)
{
	(void) address;
	freed++;
}
void (*MEMFreeToMappedMemory) (void *) = free_mapped;

int main (void)
{
	Capture frame = { 0 };
	for (unsigned i = 0; i < 2; i++) {
		stop_on_claim = i;
		stop = false;
		now = 0;
		assert (capture_take (SCREEN_INDEX_TV, 20, &stop, &frame) == CAPTURE_NO_FRAME);
		assert (state == STATE_ABANDONED && (i ? now <= POLL_MS : now >= 20));
		capture_reset ();
		assert (state == STATE_ABANDONED);
		assert (capture_take (SCREEN_INDEX_TV, 20, &stop, &frame) == CAPTURE_NO_FRAME);
		Capture late = { (uint32_t *) 0x1000, 1, 1, 1, false };
		finish (true, &late);
		assert (freed == i + 1 && state == STATE_IDLE && !frame.pixels);
	}
	stop = false;
	assert (capture_take (SCREEN_INDEX_GAMEPAD, 2, &stop, &frame) == CAPTURE_NO_FRAME);
	assert (state == STATE_IDLE && !frame.pixels);
	puts ("capture-test: ok");
	return 0;
}
