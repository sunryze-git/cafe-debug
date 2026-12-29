#include <sysapp/launch.h>
#include <coreinit/memdefaultheap.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <nn/cmpt.h>
#include <padscore/wpad.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

/* Asks the system to start the vWii System Menu. The screen type is only checked, never set. */
int main (int argc, char **argv)
{
	(void) argc;
	(void) argv;
	WHBProcInit ();
	WHBLogUdpInit ();
	WHBLogPrint ("vwii-launch: ready");
	OSSleepTicks (OSMillisecondsToTicks (1000));

	WPADInit ();
	WHBLogPrintf ("vwii-launch: WPAD motor %d speaker volume %d", WPADIsMotorEnabled (),
		      WPADGetSpeakerVolume ());

	uint32_t size = 0;
	int32_t result = CMPTGetDataSize (&size);
	WHBLogPrintf ("vwii-launch: CMPTGetDataSize %d size 0x%x", result, size);
	result = result ? result : CMPTCheckScreenState ();
	WHBLogPrintf ("vwii-launch: screen state %d", result);

	void *buffer = result ? NULL : MEMAllocFromDefaultHeapEx (size, 0x40);
	if (buffer) {
		WHBLogPrint ("vwii-launch: launching");
		result = CMPTLaunchMenu (buffer, size);
		WHBLogPrintf ("vwii-launch: CMPTLaunchMenu returned %d", result);
	} else {
		WHBLogPrint ("vwii-launch: not launching");
	}

	if (!buffer || result)
		SYSLaunchMenu ();
	while (WHBProcIsRunning ())
		OSSleepTicks (OSMillisecondsToTicks (100));
	if (buffer)
		MEMFreeToDefaultHeap (buffer);
	WPADShutdown ();
	WHBProcShutdown ();
	return 0;
}
