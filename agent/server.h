/* The TCP server thread, and the crash the screen thread (screen.c) hands it */
#pragma once
#include "block.h"

#define SERVER_PORT 7970

extern Block block;
/* Counts the crashes drawn, after the screen thread has copied their text into block.text */
extern volatile uint32_t crash_number;
/* Odd while the screen thread rewrites block.text */
extern volatile uint32_t text_revision;

#define compiler_barrier() __asm__ volatile ("" ::: "memory")

int server_run (void *argument);
