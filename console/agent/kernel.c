/* 5.5.x IOSU. Stock Mocha replaces the code at the original target after MCP
 * starts. Keep that address as the fallback for every command it owns. */
#include "kernel.h"
#include "mcp.h"

#define SVC81_SLOT 0x08141bf4
#define SVC81_ORIGINAL 0x0812cd2c
#define KERNEL_DOMAINS 0x081a4000
#define disable_irqs ((int (*) (void)) 0x0812e778)
#define restore_irqs ((void (*) (int)) 0x0812e78c)
#define clean_data ((void (*) (uint32_t, uint32_t)) 0x08120160)
#define invalidate_code ((void (*) (void)) 0x0812dcf0)

typedef uint32_t (*Command) (uint32_t, uint32_t, uint32_t, uint32_t);
int kernel_ready;

static inline volatile uint32_t *word (uint32_t address)
{
	return (volatile uint32_t *) (uintptr_t) address;
}

/* Called with IRQs masked. A selector and its data must not straddle an IOS-BSP access. */
static uint32_t agent_command (uint32_t op, uint32_t address, uint32_t value, uint32_t context)
{
	if ((address & 3) || *word (*word (CURRENT_THREAD) + THREAD_PID) != PID_MCP)
		return 0;
	if (op == KERNEL_GPU_READ || op == KERNEL_GPU_WRITE) {
		if ((*word (HW_RSTCTRL) & RSTB_CPU) || !display_register (address, op == KERNEL_GPU_WRITE, value))
			return 0;
		*word (LT_GPUINDADDR) = GPU_REGISTER_SPACE | address;
		if (op == KERNEL_GPU_READ)
			return *word (LT_GPUINDDATA);
		*word (LT_GPUINDDATA) = value;
		return 0;
	}
	if (op == KERNEL_HOLD_RESET) {
		if ((address == LT_RSTCTRL && value == RSTB_AI_I2S5)
		    || (address == HW_RSTCTRL && (value == RSTB_CPU || value == RSTB_AI_I2S3)))
			*word (address) &= ~value;
		return 0;
	}
	int writing = op == KERNEL_WRITE32;
	if (!writing && (address < 0x02000000 || address == HW_RSTCTRL))
		return *word (address);
	if (!panic_word_allowed (address, writing, value) && !fault_word_allowed (address, writing, value, context))
		return 0;
	if (!writing)
		return *word (address);
	*word (address) = value;
	clean_data (address, 4);
	invalidate_code ();
	return 0;
}

static uint32_t dispatch (uint32_t op, uint32_t address, uint32_t value, uint32_t context)
{
	if (op < KERNEL_READ32 || op > KERNEL_HOLD_RESET)
		return ((Command) SVC81_ORIGINAL) (op, address, value, context);
	int irq = disable_irqs ();
	uint32_t domains;
	__asm__ volatile ("mrc p15, 0, %0, c3, c0, 0" : "=r"(domains));
	__asm__ volatile ("mcr p15, 0, %0, c3, c0, 0" : : "r"(*word (KERNEL_DOMAINS)) : "memory");
	uint32_t result = agent_command (op, address, value, context);
	__asm__ volatile ("mcr p15, 0, %0, c3, c0, 0" : : "r"(domains) : "memory");
	restore_irqs (irq);
	return result;
}

void cafe_kernel (void)
{
	/* The table is identity-mapped. Leave an unknown kernel or an earlier plugin alone. */
	if (*word (SVC81_SLOT) != SVC81_ORIGINAL || *word (SVC81_ORIGINAL) != 0xe3a00000
	    || *word (SVC81_ORIGINAL + 4) != 0xe12fff1e)
		return;
	*word (SVC81_SLOT) = (uint32_t) (uintptr_t) dispatch;
	kernel_ready = 1;
}
