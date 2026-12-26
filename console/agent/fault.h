/* Threads that the IOSU kernel stopped after a fault or a call of IOS_Panic. With iosu_fault_screen on, the
 * bits of IOSU's processes in the kernel's panic mask are cleared and IOS_Panic respects it, so that either
 * stops only its thread and leaves it in the kernel's thread table, where the screen thread finds it. */
#pragma once
#include <stdint.h>
#include "render.h"

#define PID_BSP 2
#define PID_FS 5

typedef struct {
	/* The first stopped thread's context in the kernel, 0 without one */
	uint32_t context;
	uint32_t count;
	/* A bit for each process with a stopped thread */
	uint32_t processes;
} FaultScan;

/* Whether faults are being watched. Called by the screen thread only: once the setting is on, the first
 * call checks the kernel, clears the mask bits and patches IOS_Panic, or leaves everything alone if it is not as
 * expected. */
int fault_watch (void);

/* Finds nothing unless faults are being watched */
FaultScan fault_scan (void);

/* Reads the registers of the stopped thread at context. The rest of the report is zero. */
void fault_read (uint32_t context, FaultReport *report);

/* Panics IOSU, as without this feature, when the screen thread itself was stopped: nothing would show it */
void fault_check_screen_thread (void);
