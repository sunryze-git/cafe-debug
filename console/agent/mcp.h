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
#define SYSCALL_RESOURCE_REPLY 0x49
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
/* MCP's power transitions, Thumb code. The requests only queue a message for MCP's power worker and return 0,
 * or a negative error. The worker suspends every IOSU service in turn before it turns the console off or resets
 * it. A power off is refused until mcp_enable_transitions (1) was called as often as (0), and MCP starts out as
 * if (0) was called once. */
#define mcp_enable_transitions ((int (*) (int)) 0x0501f1fd)
#define mcp_transitions_enabled (*(const volatile uint32_t *) 0x05086d1c)
/* How many callers hold power transitions off, and the constant in mcp_enable_transitions that names its address */
#define mcp_transition_holds (*(const volatile int32_t *) 0x050702c0)
#define MCP_TRANSITION_HOLDS_LITERAL (*(const volatile uint32_t *) 0x0501f284)
#define mcp_request_power_off ((int (*) (uint32_t, uint32_t)) 0x0501f2f5)
#define mcp_request_restart ((int (*) (void)) 0x0501f11d)
/* Off, not standby */
#define MCP_FULL_POWER_OFF 0x10000
/* The request to suspend /dev/ppc_app, the first service in turn, while MCP waits for the PowerPC to answer it, or
 * 0. In the console mode 0x1e (system call 0x7a), MCP waits for a crashed PowerPC too. */
#define mcp_held_suspend (*(void *volatile *) 0x050a2760)
/* Set by the thread that serves /dev/ppc_app when the PowerPC has crashed, once it has answered a request it held */
#define mcp_powerpc_crashed (*(const volatile uint32_t *) 0x050a275c)
/* What Cafe OS shares with every program, its fonts among it, readable by MCP */
#define mcp_shared_data ((const uint8_t *) 0x18000000)
#define SHARED_DATA_SIZE 0x03000000
#define resource_reply ((int (*) (void *, int)) SYSCALL_STUB (SYSCALL_RESOURCE_REPLY))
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

enum { KERNEL_READ32 = 0x43444601,
       KERNEL_WRITE32,
       KERNEL_GPU_READ,
       KERNEL_GPU_WRITE,
       KERNEL_HOLD_RESET,
       KERNEL_BOOT_LINE,
       KERNEL_TITLE_LINE };

#define cancel_thread ((int (*) (int, int)) SYSCALL_STUB (0x02))
#define set_panic_behavior ((int (*) (int)) SYSCALL_STUB (0x75))

typedef struct {
	uint32_t write_offset, read_offset, capacity;
	char *data;
} SyslogRing;

/* MCP allocates two rings, each with a 16-byte header followed by 256 KiB of data. */
static inline const volatile SyslogRing *active_syslog (void)
{
	const volatile SyslogRing *ring = *(SyslogRing *volatile *) 0x05095ecc;
	if (!ring || ring->capacity != 0x40000 || ring->write_offset >= 0x40000
	    || ring->data != (const volatile char *) (ring + 1))
		return 0;
	return ring;
}
