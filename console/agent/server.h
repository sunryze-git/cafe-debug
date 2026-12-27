/* The TCP server thread, and the crash the screen thread (screen.c) hands it */
#pragma once
#include "block.h"

#define SERVER_PORT 7970

extern Block block;
/* Counts the crashes drawn, after the screen thread has copied their text into block.text */
extern volatile uint32_t crash_number;
/* Odd while the screen thread rewrites block.text */
extern volatile uint32_t text_revision;

/* Set by the server for the screen thread to end IOSU: 1 turns the console off, 2 restarts it */
extern volatile uint32_t shutdown_request;

#define compiler_barrier() __asm__ volatile ("" ::: "memory")

int server_run (void *argument);
