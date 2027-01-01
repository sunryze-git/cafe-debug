/* The desktop app waits for the exact build marker before requesting a restart. */
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <sysapp/launch.h>
#include <mbedtls/sha256.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>
#include <whb/sdcard.h>

#include "../installer-common/agent-install.h"
#include "module_blob.h"

int main(void)
{
    WHBProcInit();
    WHBLogUdpInit();
    int result = 0;
    if (WHBMountSdCard()) {
        AgentTarget target = {0};
        const char *error = prepare_target(WHBGetSdCardMountPath(), &target);
        if (error)
            WHBLogPrint(error);
        else
            result = install_agent(&target, module_blob, sizeof module_blob);
        free(target.previous);
        if (!WHBUnmountSdCard())
            result = 0;
    }
    if (result == 2)
        WHBLogPrint("maintenance: previous plugin remains at 9cafe.ipx.rollback");
    WHBLogPrint(result ? "RESULT: install success build:" TOOLKIT_INSTALL_BUILD_ID : "RESULT: install failure");
    OSSleepTicks(OSMillisecondsToTicks(1000));
    if (WHBProcIsRunning()) {
        SYSLaunchMenu();
        while (WHBProcIsRunning())
            OSSleepTicks(OSMillisecondsToTicks(100));
    }
    WHBProcShutdown();
    return !result;
}
