/* Host check: a failed handoff must ask Cafe OS for a way out. */
#include <assert.h>
#include <stdio.h>
#include <sysapp/launch.h>
#include <coreinit/memdefaultheap.h>
#include <coreinit/time.h>
#include <coreinit/thread.h>
#include <nn/cmpt.h>
#include <padscore/wpad.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

static int failure, menu, launches, frees, stopped;
static uint8_t test_buffer[64];

#define main launch
#define WHBProcInit() ((void) 0)
#define WHBLogUdpInit() ((void) 0)
#define WHBLogPrint(...) ((void) 0)
#define WHBLogPrintf(...) ((void) 0)
#define WPADInit() ((void) 0)
#define WPADShutdown() ((void) 0)
#define OSSleepTicks(...) ((void) 0)
#define WHBProcIsRunning() 0
#define WHBProcShutdown() (stopped++)
#define SYSLaunchMenu() (menu++)
#define CMPTGetDataSize(size) (*(size) = sizeof test_buffer, failure == 1 ? -1 : 0)
#define CMPTCheckScreenState() (failure == 2 ? -1 : 0)
#define MEMAllocFromDefaultHeapEx(size, alignment) (failure == 3 ? NULL : test_buffer)
#define CMPTLaunchMenu(ptr, length) (launches++, failure == 4 ? -1 : 0)
#define MEMFreeToDefaultHeap(ptr) (frees++)
#include "main.c"
#undef main

int main (void)
{
	for (failure = 0; failure <= 4; failure++) {
		menu = launches = frees = stopped = 0;
		launch (0, NULL);
		assert (launches == (failure == 0 || failure == 4));
		assert (frees == launches && stopped == 1 && menu == (failure != 0));
	}
	puts ("Wii Mode: launch accepted or returned to menu on failure");
	return 0;
}
