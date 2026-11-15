/* Keeps the PowerPC's per-core idle times visible to the IOSU agent.
 *
 * Cafe OS adds the time each core spends idle to a context in coreinit's data. The PowerPC holds
 * those lines in its write-back cache, so the agent, which reads RAM, sees stale values while an
 * application's memory traffic is light. This plugin writes the lines back every 100 ms from a
 * thread of the running application; nothing else is read or changed. */
#include <malloc.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include <coreinit/cache.h>
#include <coreinit/debug.h>
#include <coreinit/dynload.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <wups.h>

WUPS_PLUGIN_NAME ("CPU idle flusher");
WUPS_PLUGIN_DESCRIPTION ("Writes the per-core idle times back to RAM so the toolkit agent can read them.");
WUPS_PLUGIN_VERSION ("v0.1");
WUPS_PLUGIN_AUTHOR ("sunryze");
WUPS_PLUGIN_LICENSE ("MIT");

#define CORES 3
#define CONTEXTS_OFFSET 0x10
#define CONTEXT_BYTES 0x320
#define FLUSH_MILLISECONDS 100
#define STACK_SIZE 0x2000
/* Short and frequent, so it must run even when the application keeps every core busy */
#define PRIORITY 2

static const char tag[8] = { 'i', 'D', 'l', 'E', 'c', 'N', 't', 'X' };

static OSThread thread __attribute__ ((aligned (16)));
static uint8_t *stack;
static void *contexts;
static volatile bool stop;
static bool running;

/* The idle contexts of the running application's coreinit, or NULL if the layout is not as measured */
static void *find_contexts (void)
{
	OSDynLoad_Module coreinit;
	void *lock = NULL;
	if (OSDynLoad_Acquire ("coreinit", &coreinit) != OS_DYNLOAD_OK)
		return NULL;
	OSDynLoad_Error error = OSDynLoad_FindExport (coreinit, true, "__OSSchedulerLock", &lock);
	OSDynLoad_Release (coreinit);
	if (error != OS_DYNLOAD_OK || !lock)
		return NULL;
	uint8_t *first = (uint8_t *) lock + CONTEXTS_OFFSET;
	for (int core = 0; core < CORES; core++) {
		if (memcmp (first + core * CONTEXT_BYTES, tag, sizeof tag) != 0)
			return NULL;
	}
	return first;
}

static int flush_loop (int argc, const char **argv)
{
	(void) argc;
	(void) argv;
	while (!stop) {
		DCFlushRange (contexts, CORES * CONTEXT_BYTES);
		OSSleepTicks (OSMillisecondsToTicks (FLUSH_MILLISECONDS));
	}
	return 0;
}

ON_APPLICATION_START ()
{
	contexts = find_contexts ();
	if (!contexts) {
		OSReport ("cpu-flusher: idle contexts not found, not flushing\n");
		return;
	}
	stack = memalign (16, STACK_SIZE);
	stop = false;
	if (!stack || !OSCreateThread (&thread, flush_loop, 0, NULL, stack + STACK_SIZE, STACK_SIZE, PRIORITY,
				       OS_THREAD_ATTRIB_AFFINITY_ANY)) {
		OSReport ("cpu-flusher: cannot start the flush thread\n");
		free (stack);
		stack = NULL;
		return;
	}
	OSSetThreadName (&thread, "cpu-flusher");
	OSResumeThread (&thread);
	running = true;
	OSReport ("cpu-flusher: flushing idle contexts at %p every %d ms\n", contexts, FLUSH_MILLISECONDS);
}

ON_APPLICATION_ENDS ()
{
	if (!running)
		return;
	stop = true;
	OSJoinThread (&thread, NULL);
	free (stack);
	stack = NULL;
	running = false;
}
