#include "mcp.h"

#ifdef CAFE_SMOKE
static uint8_t stack[4096] __attribute__ ((aligned (8)));

static int run (void *unused)
{
	(void) unused;
	for (unsigned attempt = 0; attempt < 300; attempt++) {
		mcp_usleep (100000);
		if (active_syslog ()) {
			mcp_printf ("cafe-debug: smoke MCP thread started\n");
			break;
		}
	}
	return 0;
}
#else
static uint8_t stack[8192] __attribute__ ((aligned (8)));
extern int run (void *);
extern int kernel_ready;
#endif

/* Called before MCP's main thread. Neither entry waits for a service. */
void cafe_start (void)
{
#ifndef CAFE_SMOKE
	if (!kernel_ready)
		return;
#endif
	int id = create_thread (run, 0, stack + sizeof stack, sizeof stack, 0x78, 1);
	if (id >= 0 && start_thread (id) < 0)
		cancel_thread (id, 0);
}
