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

/* Per display controller, the TV's and then the GamePad's: GRPH enable, control, swap control, primary surface
 * address, pitch, X end and Y end. Returns 0 when a stopped thread keeps the registers to itself. */
#define HEAD_REGISTERS 7
int display_heads (uint32_t heads[2][HEAD_REGISTERS]);

int server_run (void *argument);
