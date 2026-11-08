#include "toolkit.h"
#include "agent_blob.h"
#include "agent_layout.h"
#include "ios_kernel/source/instant_patches_common.h"
#include <algorithm>
#include <coreinit/debug.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <cstring>
#include <mocha/mocha.h>

namespace {
    constexpr uint32_t SVC_CREATE_THREAD      = 0x00;
    constexpr uint32_t SVC_START_THREAD       = 0x07;
    constexpr uint32_t SVC_FLUSH_DCACHE       = 0x52;
    constexpr uint32_t SVC_SET_PANIC_BEHAVIOR = 0x75;
    constexpr uint32_t RESET_ON_PANIC         = 1;
    constexpr uint32_t CHUNK_SIZE             = 0x1000;

    // MochaPayload's own server threads use this priority and flag
    constexpr uint32_t AGENT_PRIORITY = 0x78;
    constexpr uint32_t AGENT_FLAGS    = 1;
    constexpr int READY_POLLS         = 20;
    constexpr int READY_POLL_MS       = 100;

    static_assert(sizeof(agent_blob) <= TOOLKIT_TEXT_LENGTH, "the agent does not fit the toolkit's region");

    struct Patch {
        uint32_t address, original, patched;
    };

    // MCP's calls to the panic function, as experiments/keep-iosu patches them
    const Patch patches[] = {
            {0x05034554, 0xf024fe94, 0x46c046c0},
            {0x05020414, 0x1c31f038, 0x1c3146c0},
            {0x05020418, 0xff33e7d2, 0x46c0e7d2},
    };

    bool SetPanicBehavior() {
        uint32_t mode = RESET_ON_PANIC;
        int32_t result = -1;
        OSReport("toolkit: SetPanicBehavior(1)\n");
        if (Mocha_IOSUCallSVC(SVC_SET_PANIC_BEHAVIOR, &mode, 1, &result) != MOCHA_RESULT_SUCCESS || result < 0) {
            OSReport("toolkit: SetPanicBehavior failed with %d\n", result);
            return false;
        }
        return true;
    }

    bool WriteAgent() {
        OSReport("toolkit: writing %u bytes of code to %08x\n", (uint32_t) sizeof(agent_blob), TOOLKIT_TEXT_START);
        for (uint32_t offset = 0; offset < sizeof(agent_blob); offset += CHUNK_SIZE) {
            uint32_t size = std::min<uint32_t>(sizeof(agent_blob) - offset, CHUNK_SIZE);
            if (Mocha_IOSUMemoryWrite(TOOLKIT_TEXT_START + offset, agent_blob + offset, size) != MOCHA_RESULT_SUCCESS) {
                OSReport("toolkit: the write failed at %08x\n", TOOLKIT_TEXT_START + offset);
                return false;
            }
        }
        for (uint32_t offset = 0; offset < sizeof(agent_blob); offset += CHUNK_SIZE) {
            uint8_t read[CHUNK_SIZE];
            uint32_t size = std::min<uint32_t>(sizeof(agent_blob) - offset, CHUNK_SIZE);
            if (Mocha_IOSUMemoryRead(TOOLKIT_TEXT_START + offset, read, size) != MOCHA_RESULT_SUCCESS || memcmp(read, agent_blob + offset, size) != 0) {
                OSReport("toolkit: the code differs at %08x\n", TOOLKIT_TEXT_START + offset);
                return false;
            }
        }
        uint32_t arguments[] = {TOOLKIT_TEXT_START, sizeof(agent_blob)};
        int32_t result       = -1;
        if (Mocha_IOSUCallSVC(SVC_FLUSH_DCACHE, arguments, 2, &result) != MOCHA_RESULT_SUCCESS || result < 0) {
            OSReport("toolkit: cleaning the data cache failed with %d\n", result);
            return false;
        }
        return true;
    }

    bool WaitUntilReady() {
        for (int poll = 0; poll < READY_POLLS; poll++) {
            uint32_t ready = 0;
            Mocha_IOSUMemoryRead(AGENT_READY, (uint8_t *) &ready, sizeof(ready));
            if (ready) {
                return true;
            }
            OSSleepTicks(OSMillisecondsToTicks(READY_POLL_MS));
        }
        return false;
    }

    bool StartAgent() {
        uint32_t create[] = {AGENT_ENTRY, 0, AGENT_STACK_TOP, AGENT_STACK_SIZE, AGENT_PRIORITY, AGENT_FLAGS};
        int32_t thread    = -1;
        OSReport("toolkit: IOS_CreateThread\n");
        if (Mocha_IOSUCallSVC(SVC_CREATE_THREAD, create, 6, &thread) != MOCHA_RESULT_SUCCESS || thread < 0) {
            OSReport("toolkit: IOS_CreateThread failed with %d\n", thread);
            return false;
        }
        uint32_t start[] = {(uint32_t) thread};
        int32_t result   = -1;
        OSReport("toolkit: IOS_StartThread %d\n", thread);
        if (Mocha_IOSUCallSVC(SVC_START_THREAD, start, 1, &result) != MOCHA_RESULT_SUCCESS || result < 0) {
            OSReport("toolkit: IOS_StartThread failed with %d\n", result);
            return false;
        }
        if (!WaitUntilReady()) {
            OSReport("toolkit: agent thread %d did not report ready\n", thread);
            return false;
        }
        OSReport("toolkit: agent thread %d is watching the syslog\n", thread);
        return true;
    }

    uint32_t ReadKernel(uint32_t address) {
        uint32_t value = 0;
        Mocha_IOSUKernelRead32(address, &value);
        return value;
    }

    bool PatchMcpPanicCalls() {
        for (const Patch &patch : patches) {
            if (ReadKernel(patch.address) != patch.original) {
                OSReport("toolkit: %08x is not the expected code, MCP's panic calls stay\n", patch.address);
                return false;
            }
        }
        for (const Patch &patch : patches) {
            Mocha_IOSUKernelWrite32(patch.address, patch.patched);
        }
        for (const Patch &patch : patches) {
            if (ReadKernel(patch.address) != patch.patched) {
                OSReport("toolkit: the patch at %08x did not take\n", patch.address);
                return false;
            }
        }
        OSReport("toolkit: MCP's panic calls patched\n");
        return true;
    }
} // namespace

void InstallToolkit() {
    if (Mocha_InitLibrary() != MOCHA_RESULT_SUCCESS) {
        OSReport("toolkit: Mocha_InitLibrary failed\n");
        return;
    }
    if (SetPanicBehavior() && WriteAgent() && StartAgent()) {
        PatchMcpPanicCalls();
    }
    Mocha_DeInitLibrary();
}
