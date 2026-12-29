#include <cstring>
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>

#include <mocha/mocha.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <sysapp/launch.h>

namespace {

constexpr uint32_t kPanicBehavior = 0x75;
constexpr uint32_t kHeapAllocAligned = 0x28;
constexpr uint32_t kHeapFree = 0x29;
constexpr uint32_t kOpen = 0x33;
constexpr uint32_t kClose = 0x34;
constexpr uint32_t kIoctl = 0x38;
constexpr uint32_t kCrossProcessHeap = 0xcaff;
constexpr uint32_t kBufferSize = 0x100;
constexpr uint32_t kDeviceOffset = 0;
constexpr uint32_t kInputOffset = 0x40;
constexpr uint32_t kOutputOffset = 0xc0;
void Log(const char *line)
{
    WHBLogPrint(line);
}

void Logf(const char *format, uint32_t a, uint32_t b)
{
    char line[192];
    snprintf(line, sizeof(line), format, a, b);
    Log(line);
}

bool CallSvc(uint32_t svc, uint32_t *args, uint32_t count, int32_t *result)
{
    const int status = Mocha_IOSUCallSVC(svc, args, count, result);
    if (status != MOCHA_RESULT_SUCCESS || *result < 0) {
        Logf("maintenance: SVC %08x failed status=%08x", svc, static_cast<uint32_t>(status));
        Logf("maintenance: IOSU service result=%08x", static_cast<uint32_t>(*result), 0);
        return false;
    }
    return true;
}

class IosBsp {
public:
    bool Start()
    {
        uint32_t args[] = {kCrossProcessHeap, kBufferSize, 64};
        int32_t result = -1;
        if (!CallSvc(kHeapAllocAligned, args, 3, &result) || result == 0)
            return false;
        buffer_ = static_cast<uint32_t>(result);
        if ((buffer_ & 63) != 0) {
            Log("maintenance: IOSU allocation is not 64-byte aligned");
            return false;
        }

        static const char device[] = "/dev/bsp";
        if (Mocha_IOSUMemoryWrite(buffer_ + kDeviceOffset,
                                  reinterpret_cast<const uint8_t *>(device), sizeof(device)) != MOCHA_RESULT_SUCCESS) {
            Log("maintenance: failed writing IOSU device path");
            return false;
        }
        uint32_t open_args[] = {buffer_ + kDeviceOffset, 0};
        result = -1;
        if (!CallSvc(kOpen, open_args, 2, &result))
            return false;
        fd_ = result;
        return true;
    }

    bool ReadLed(uint8_t *value)
    {
        if (!PrepareLedInput(0))
            return false;
        if (!Ioctl(5, 0x48, 1))
            return false;
        uint8_t byte = 0;
        if (Mocha_IOSUMemoryRead(buffer_ + kOutputOffset, &byte, 1) != MOCHA_RESULT_SUCCESS) {
            Log("maintenance: BSP LED output read failed");
            return false;
        }
        *value = byte;
        return true;
    }

    bool WriteLed(uint8_t value)
    {
        if (!PrepareLedInput(value) || !Ioctl(6, 0x49, 0))
            return false;
        return true;
    }

    bool Cleanup()
    {
        bool ok = true;
        if (fd_ >= 0) {
            uint32_t args[] = {static_cast<uint32_t>(fd_)};
            int32_t result = -1;
            if (!CallSvc(kClose, args, 1, &result)) {
                Log("maintenance: BSP close failed");
                ok = false;
            }
            fd_ = -1;
        }
        if (buffer_ != 0) {
            uint32_t args[] = {kCrossProcessHeap, buffer_};
            int32_t result = -1;
            if (!CallSvc(kHeapFree, args, 2, &result)) {
                Log("maintenance: IOSU buffer free failed");
                ok = false;
            }
            buffer_ = 0;
        }
        return ok;
    }

private:
    bool PrepareLedInput(uint8_t payload)
    {
        uint8_t input[0x49] = {};
        memcpy(input, "SMC", 4);
        input[0x20 + 3] = 0;
        memcpy(input + 0x24, "NotificationLED", sizeof("NotificationLED"));
        input[0x47] = 1;
        input[0x48] = payload;
        if (Mocha_IOSUMemoryWrite(buffer_ + kInputOffset, input, sizeof(input)) != MOCHA_RESULT_SUCCESS) {
            Log("maintenance: failed writing IOSU LED request");
            return false;
        }
        return true;
    }

    bool Ioctl(uint32_t command, uint32_t input_length, uint32_t output_length)
    {
        uint32_t args[] = {static_cast<uint32_t>(fd_), command,
                           buffer_ + kInputOffset, input_length,
                           output_length ? buffer_ + kOutputOffset : 0, output_length};
        int32_t result = -1;
        if (!CallSvc(kIoctl, args, 6, &result))
            return false;
        if (result != 0) {
            Logf("maintenance: BSP ioctl %08x returned %08x", command, static_cast<uint32_t>(result));
            return false;
        }
        return true;
    }

    uint32_t buffer_ = 0;
    int32_t fd_ = -1;
};

bool ResetOnPanic()
{
    uint32_t mode = 1;
    int32_t result = -1;
    Log("maintenance: SetPanicBehavior(1)");
    return CallSvc(kPanicBehavior, &mode, 1, &result);
}

bool RunLedTest()
{
    IosBsp bsp;
    if (!bsp.Start()) {
        bsp.Cleanup();
        return false;
    }

    uint8_t original = 0;
    bool ok = bsp.ReadLed(&original);
    if (ok)
        Logf("maintenance: original NotificationLED=0x%02x", original, 0);
    bool write_attempted = false;
    for (uint32_t step = 0; ok && step < 12; ++step) {
        const uint8_t value = (step & 1) == 0 ? 0x20 : 0x08;
        Logf("maintenance: LED write %u value=0x%02x", step + 1, value);
        write_attempted = true;
        if (!bsp.WriteLed(value)) {
            ok = false;
            break;
        }
        OSSleepTicks(OSMillisecondsToTicks(500));
        uint8_t actual = 0;
        if (!bsp.ReadLed(&actual)) {
            ok = false;
            break;
        }
        Logf("maintenance: LED readback expected=0x%02x actual=0x%02x", value, actual);
        if (actual != value) {
            Log("maintenance: LED readback mismatch");
            ok = false;
        }
    }

    if (write_attempted) {
        Logf("maintenance: restoring NotificationLED=0x%02x", original, 0);
        const bool wrote = bsp.WriteLed(original);
        uint8_t restored = 0;
        const bool read = wrote && bsp.ReadLed(&restored);
        Logf("maintenance: restored NotificationLED=0x%02x verified=%u", restored, read && restored == original);
        if (!read || restored != original)
            ok = false;
    }
    const bool cleaned = bsp.Cleanup();
    return ok && cleaned;
}

void Finish()
{
    OSSleepTicks(OSMillisecondsToTicks(1000));
    if (WHBProcIsRunning()) {
        Log("maintenance: returning to menu");
        SYSLaunchMenu();
        while (WHBProcIsRunning())
            OSSleepTicks(OSMillisecondsToTicks(100));
    }
    WHBProcShutdown();
}

} // namespace

int main()
{
    WHBProcInit();
    WHBLogUdpInit();
    bool ok = Mocha_InitLibrary() == MOCHA_RESULT_SUCCESS;
    if (ok) {
        ok = ResetOnPanic() && RunLedTest();
        Mocha_DeInitLibrary();
    }
    Log(ok ? "RESULT: led-test success" : "RESULT: led-test failure");
    Finish();
    return ok ? 0 : 1;
}
