#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <sysapp/launch.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

int main (int argc, char **argv)
{
	(void) argc;
	(void) argv;
	WHBProcInit ();
	WHBLogUdpInit ();
	WHBLogPrint ("runner-target: ready");
	for (unsigned i = 0; i < 20 && WHBProcIsRunning (); i++)
		OSSleepTicks (OSMillisecondsToTicks (100));
	if (WHBProcIsRunning ()) {
		WHBLogPrint ("runner-target: requesting menu");
		SYSLaunchMenu ();
		while (WHBProcIsRunning ())
			OSSleepTicks (OSMillisecondsToTicks (100));
	}
	WHBLogPrint ("runner-target: done");
	WHBProcShutdown ();
	return 0;
}
