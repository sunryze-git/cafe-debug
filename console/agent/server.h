/* The TCP server thread, and the crash the screen thread (screen.c) hands it */
#pragma once
#include "block.h"

#define SERVER_PORT 7970

extern Block block;
/* Counts the crashes drawn, after the screen thread has copied their text into block.text */
extern volatile uint32_t crash_number;
/* Odd while the screen thread rewrites block.text */
extern volatile uint32_t text_revision;

extern DisplayTrace display_trace;
/* Odd while the screen thread records display_trace */
extern volatile uint32_t trace_revision;
/* Set by the server; the screen thread records the next title switch, then clears it */
extern volatile uint32_t trace_armed;

#define compiler_barrier() __asm__ volatile ("" ::: "memory")

int server_run (void *argument);
