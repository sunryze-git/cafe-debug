/* IOS-MCP's functions. System call stubs are ARM functions of eight bytes, in the order of IOSU's
 * system call numbers. */
#pragma once
#include <stdint.h>

#define SYSCALL_STUBS 0x050567ec
#define SYSCALL_STUB(number) (SYSCALL_STUBS + (number) * 8)

#define SYSCALL_CREATE_THREAD 0x00
#define SYSCALL_START_THREAD 0x07
#define SYSCALL_ALLOC_ALIGN 0x28
#define SYSCALL_FREE 0x29
#define SYSCALL_OPEN 0x33
#define SYSCALL_CLOSE 0x34
#define SYSCALL_IOCTL 0x38
#define SYSCALL_IOCTLV 0x39
#define SYSCALL_INVALIDATE_DCACHE 0x51
#define SYSCALL_FLUSH_DCACHE 0x52
#define SYSCALL_SHUTDOWN 0x72
#define SYSCALL_KERNEL_COMMAND 0x81

#define mcp_usleep ((void (*) (uint32_t)) 0x050564e4)
/* Writes to the system log. MCP's printf at 0x05055438 only leads here when MochaPayload boots without
 * Stroopwafel. */
#define mcp_printf ((int (*) (const char *, ...)) 0x0503dcf8)
/* Formats its message for the system log and panics IOSU */
#define mcp_panic ((void (*) (const char *, ...)) 0x05056c2c)
/* Ends MCP's thread that watches the PowerPC's heartbeat, as MCP does when it stops the PowerPC. Thumb code. */
#define mcp_stop_heartbeat ((int (*) (void)) 0x050202b9)
#define create_thread ((int (*) (int (*) (void *), void *, void *, uint32_t, uint32_t, uint32_t)) \
			       SYSCALL_STUB (SYSCALL_CREATE_THREAD))
#define start_thread ((int (*) (int)) SYSCALL_STUB (SYSCALL_START_THREAD))
#define alloc_align ((void *(*) (uint32_t, uint32_t, uint32_t) ) SYSCALL_STUB (SYSCALL_ALLOC_ALIGN))
#define free_memory ((void (*) (uint32_t, void *)) SYSCALL_STUB (SYSCALL_FREE))
#define open_device ((int (*) (const char *, int)) SYSCALL_STUB (SYSCALL_OPEN))
#define close_device ((int (*) (int)) SYSCALL_STUB (SYSCALL_CLOSE))
#define ioctl ((int (*) (int, uint32_t, const void *, uint32_t, void *, uint32_t)) \
		       SYSCALL_STUB (SYSCALL_IOCTL))
#define ioctlv ((int (*) (int, uint32_t, uint32_t, uint32_t, void *)) SYSCALL_STUB (SYSCALL_IOCTLV))
#define invalidate_dcache ((void (*) (const volatile void *, uint32_t)) SYSCALL_STUB (SYSCALL_INVALIDATE_DCACHE))
#define flush_dcache ((void (*) (const volatile void *, uint32_t)) SYSCALL_STUB (SYSCALL_FLUSH_DCACHE))
#define shutdown_ios ((void (*) (uint32_t)) SYSCALL_STUB (SYSCALL_SHUTDOWN))
#define kernel_command ((uint32_t (*) (uint32_t, uint32_t, uint32_t, uint32_t)) SYSCALL_STUB (SYSCALL_KERNEL_COMMAND))

#define KERNEL_READ32 1
#define KERNEL_WRITE32 2
