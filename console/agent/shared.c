#include "shared.h"
#include "mcp.h"

void *shared_alloc (uint32_t size)
{
	size = (size + SHARED_ALIGNMENT - 1) & ~(SHARED_ALIGNMENT - 1);
	uint32_t *memory = alloc_align (SHARED_HEAP, size, SHARED_ALIGNMENT);
	if (memory)
		for (uint32_t i = 0; i < size / 4; i++)
			memory[i] = 0;
	return memory;
}

void shared_free (void *memory)
{
	if (memory)
		free_memory (SHARED_HEAP, memory);
}
