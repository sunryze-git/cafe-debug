#include <stdint.h>
#include <stdio.h>

#include <coreinit/cache.h>
#include <coreinit/memorymap.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <mocha/mocha.h>
#include <sysapp/launch.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

#define BUFFER_SIZE 0x10040
#define SET_PANIC_BEHAVIOR 0x75
#define RESET_ON_PANIC 1
#define LIFETIME_SECONDS 120

static uint8_t buffer[BUFFER_SIZE] __attribute__ ((aligned (64)));

int main (int argc, char **argv)
{
	(void) argc;
	(void) argv;
	WHBProcInit ();
	WHBLogUdpInit ();
	if (Mocha_InitLibrary () != MOCHA_RESULT_SUCCESS) {
		WHBLogPrint ("memory-target: Mocha unavailable");
		goto finish;
	}
	uint32_t mode = RESET_ON_PANIC;
	int32_t result = -1;
	WHBLogPrint ("memory-target: SetPanicBehavior(1)");
	MochaUtilsStatus status = Mocha_IOSUCallSVC (SET_PANIC_BEHAVIOR, &mode, 1, &result);
	Mocha_DeInitLibrary ();
	if (status != MOCHA_RESULT_SUCCESS || result < 0) {
		WHBLogPrint ("memory-target: SetPanicBehavior failed");
		goto finish;
	}
	for (uint32_t i = 0; i < sizeof buffer; i++)
		buffer[i] = (uint8_t) (i * 37 + 11);
	DCFlushRange (buffer, sizeof buffer);
	uint32_t physical = OSEffectiveToPhysical ((uint32_t) buffer);
	if (physical < 0x50000000 || physical > 0x90000000 - sizeof buffer) {
		WHBLogPrint ("memory-target: buffer outside foreground MEM2");
		goto finish;
	}
	for (uint32_t seconds = 0; seconds < LIFETIME_SECONDS && WHBProcIsRunning (); seconds++) {
		char line[160];
		snprintf (line, sizeof line, "memory-target: ready effective=%08x physical=%08x size=%08x",
			  (uint32_t) buffer, physical, (uint32_t) sizeof buffer);
		WHBLogPrint (line);
		OSSleepTicks (OSSecondsToTicks (1));
	}
finish:
	/* A new WIILOAD launch can already have asked this process to exit. */
	if (WHBProcIsRunning ()) {
		WHBLogPrint ("memory-target: requesting menu");
		SYSLaunchMenu ();
		while (WHBProcIsRunning ())
			OSSleepTicks (OSMillisecondsToTicks (100));
	}
	WHBLogPrint ("memory-target: exiting");
	WHBProcShutdown ();
	return 0;
}
