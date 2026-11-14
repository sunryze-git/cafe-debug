#include <stdint.h>
#include <stddef.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>

#include <algorithm>
#include <string>
#include <vector>

#include <sys/stat.h>

#include <mocha/mocha.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>
#include <whb/sdcard.h>

#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <sysapp/launch.h>

#include "module_blob.h"

#ifndef TOOLKIT_INSTALL_BUILD_ID
#define TOOLKIT_INSTALL_BUILD_ID ""
#endif

#ifndef TOOLKIT_DEFAULT_INSTALL
#define TOOLKIT_DEFAULT_INSTALL 0
#endif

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
constexpr uint32_t kMaxModuleSize = 2 * 1024 * 1024;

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

uint32_t Crc32(const std::vector<uint8_t> &data)
{
    uint32_t crc = 0xffffffff;
    for (uint8_t byte : data) {
        crc ^= byte;
        for (unsigned bit = 0; bit < 8; ++bit)
            crc = (crc & 1) ? (crc >> 1) ^ 0xedb88320 : crc >> 1;
    }
    return ~crc;
}

bool ReadFile(const std::string &path, std::vector<uint8_t> *data)
{
    FILE *file = fopen(path.c_str(), "rb");
    if (!file)
        return false;
    bool ok = fseek(file, 0, SEEK_END) == 0;
    long size = ok ? ftell(file) : -1;
    ok = ok && size >= 0 && static_cast<uint32_t>(size) <= kMaxModuleSize && fseek(file, 0, SEEK_SET) == 0;
    if (ok) {
        data->resize(static_cast<size_t>(size));
        ok = size == 0 || fread(data->data(), 1, data->size(), file) == data->size();
    }
    if (fclose(file) != 0)
        ok = false;
    return ok;
}

bool PathExists(const std::string &path)
{
    struct stat info;
    return stat(path.c_str(), &info) == 0 || errno != ENOENT;
}

bool WriteFile(const std::string &path, const std::vector<uint8_t> &data)
{
    FILE *file = fopen(path.c_str(), "wb");
    if (!file)
        return false;
    const bool ok = data.empty() || fwrite(data.data(), 1, data.size(), file) == data.size();
    const bool closed = fclose(file) == 0;
    return ok && closed;
}

bool IsRpx(const std::vector<uint8_t> &data)
{
    return data.size() >= 4 && data[0] == 0x7f && data[1] == 'E' && data[2] == 'L' && data[3] == 'F';
}

bool ReadbackEquals(const std::string &path, const std::vector<uint8_t> &expected)
{
    std::vector<uint8_t> actual;
    return ReadFile(path, &actual) && actual == expected;
}

bool RunInstall()
{
    if (!WHBMountSdCard()) {
        Log("maintenance: SD mount failed");
        return false;
    }
    const char *mount = WHBGetSdCardMountPath();
    if (!mount || !mount[0]) {
        Log("maintenance: SD mount path unavailable");
        WHBUnmountSdCard();
        return false;
    }
    const std::string target = std::string(mount) + "/wiiu/environments/aroma/modules/setup/00_mocha.rpx";
    Log("maintenance: install target is SD /wiiu/environments/aroma/modules/setup/00_mocha.rpx");
    std::vector<uint8_t> old_module;
    bool ok = ReadFile(target, &old_module) && IsRpx(old_module);
    if (!ok)
        Log("maintenance: existing module missing, oversized, unreadable, or not ELF");
    std::vector<uint8_t> replacement(module_blob, module_blob + sizeof(module_blob));
    if (!IsRpx(replacement) || replacement.size() > kMaxModuleSize) {
        Log("maintenance: embedded replacement is not ELF or exceeds 2 MiB");
        ok = false;
    }

    if (ok) {
        char backup_suffix[48];
        snprintf(backup_suffix, sizeof(backup_suffix), ".before-led-%08x.bak", Crc32(old_module));
        const std::string backup = target + backup_suffix;
        Log(backup.c_str());
        Logf("maintenance: module CRC32 old=%08x new=%08x", Crc32(old_module), Crc32(replacement));
        std::vector<uint8_t> prior;
        if (PathExists(backup)) {
            if (!ReadFile(backup, &prior) || prior != old_module) {
                Log("maintenance: existing backup differs; refusing overwrite");
                ok = false;
            }
        } else if (!WriteFile(backup, old_module) || !ReadbackEquals(backup, old_module)) {
            Log("maintenance: backup write or verification failed");
            ok = false;
        }

        if (ok && (!WriteFile(target, replacement) || !ReadbackEquals(target, replacement))) {
            Log("maintenance: install write or verification failed; restoring original");
            if (WriteFile(target, old_module) && ReadbackEquals(target, old_module))
                Log("maintenance: original module restored and verified");
            else
                Log("maintenance: rollback failed");
            ok = false;
        }
    }
    if (!WHBUnmountSdCard()) {
        Log("maintenance: SD unmount failed");
        ok = false;
    }
    return ok;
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

int main(int argc, char **argv)
{
    WHBProcInit();
    WHBLogUdpInit();

    const char *mode = argc > 1 ? argv[1] : (TOOLKIT_DEFAULT_INSTALL ? "install" : "led-test");
    /* WIILOAD can place its first application argument in argv[0]. */
    if (argc == 1 && (strcmp(argv[0], "install") == 0 || strcmp(argv[0], "led-test") == 0))
        mode = argv[0];
    if (argc > 2 || (strcmp(mode, "led-test") != 0 && strcmp(mode, "install") != 0)) {
        Log("maintenance: usage: toolkit-maintenance [led-test|install]");
        Log("RESULT: failure");
        Finish();
        return 2;
    }
    Log(strcmp(mode, "install") == 0 ? "maintenance: mode=install" : "maintenance: mode=led-test");

    const bool mocha_initialized = Mocha_InitLibrary() == MOCHA_RESULT_SUCCESS;
    bool ok = mocha_initialized;
    if (!mocha_initialized)
        Log("maintenance: Mocha initialization failed");
    if (ok && strcmp(mode, "led-test") == 0 && !ResetOnPanic())
        ok = false;
    if (ok) {
        if (strcmp(mode, "install") == 0)
            ok = RunInstall();
        else
            ok = RunLedTest();
    }
    if (strcmp(mode, "install") == 0) {
        if (ok && TOOLKIT_INSTALL_BUILD_ID[0])
            Log("RESULT: install success build:" TOOLKIT_INSTALL_BUILD_ID);
        else
            Log(ok ? "RESULT: install success" : "RESULT: install failure");
    } else
        Log(ok ? "RESULT: led-test success" : "RESULT: led-test failure");
    if (mocha_initialized)
        Mocha_DeInitLibrary();
    Finish();
    return ok ? 0 : 1;
}
