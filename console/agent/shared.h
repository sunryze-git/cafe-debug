/* Buffers for calls into other IOSU processes, which only reach the heap the processes share */
#pragma once
#include <stdint.h>

#define SHARED_HEAP 0xcaff
#define SHARED_ALIGNMENT 0x40

typedef struct {
	void *pointer;
	uint32_t length, unused;
} Vector;

/* Zeroed, 0 when the heap is full */
void *shared_alloc (uint32_t size);
void shared_free (void *memory);
