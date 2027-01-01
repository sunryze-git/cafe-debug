/* 5.5.x IOSU. Stock Mocha replaces the code at the original target after MCP
 * starts. Keep that address as the fallback for every command it owns. */
#include "kernel.h"
#include "boot.h"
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

/* MCP starts filling this record before it loads the PowerPC kernel or asks BSP to release reset. */
#define PPC_BOOT_RECORD 0x050a2764
#define LT_TIMER 0x0d800010
/* About ten seconds at 1.9 ticks per microsecond. */
#define BOOT_LIMIT 19000000

static uint32_t boot_started;
static int boot_clock_set;
static volatile uint32_t boot_heads;
uint32_t boot_pixels[1280] __attribute__ ((aligned (64)));

/* Only inherit a buffer minute actually used for text. Its final printf before jumping to IOS is
 * "Jumping to IOS... GO GO GO". Check its 26 8x8 cells at the ten-pixel line spacing of minute b021630.
 * A blank fastboot buffer or another layout is not a handoff. Never probe the GPU to find out. */
static int minute_log (const BootDisplay *display)
{
	const volatile uint32_t *base = word (display->address);
	for (uint32_t y = 10; y + 8 <= display->height; y += 10) {
		const volatile uint32_t *start = base + y * display->pitch + 10;
		if (start[2] != 0xffffffff || start[0])
			continue;
		uint32_t hash = 2166136261u;
		for (uint32_t row = 0; row < 8; row++)
			for (uint32_t x = 0; x < 26 * 8; x++) {
				uint32_t pixel = start[row * display->pitch + x];
				if (pixel && pixel != 0xffffffff)
					return 0;
				hash = (hash ^ (pixel & 1)) * 16777619u;
			}
		if (hash == 0xbc1c33e9)
			return 1;
	}
	return 0;
}

/* Called once by the MCP screen thread, with interrupts enabled. BSP's Sys initialization sets
 * the reset bits and the kernel maps the buffers before MCP starts. Neither is assured at kern_entry. */
int find_boot_displays (void)
{
	if (*word (PPC_BOOT_RECORD) || (kernel_command (KERNEL_READ32, HW_RSTCTRL, 0, 0) & RSTB_CPU))
		return 0;
	uint32_t heads = 0;
	for (uint32_t i = 0; i < BOOT_DISPLAYS; i++)
		if (minute_log (&boot_displays[i]))
			heads |= 1u << i;
	boot_heads = heads;
	/* Launch may have started while we were looking for the text. */
	return heads && kernel_command (KERNEL_BOOT_LINE, 0, 0, 0);
}

/* The single ARM core cannot run MCP's launch code or BSP's reset sequence between the check and
 * the cache clean. Only this one scanline is copied with IRQs masked. No caller supplies a pointer. */
static uint32_t boot_line (uint32_t address, uint32_t y)
{
	if (!boot_heads)
		return 0;
	/* IOSU zeroes LT_TIMER after kern_entry. Start once, on MCP's first handoff check. */
	uint32_t now = *word (LT_TIMER);
	if (!boot_clock_set) {
		boot_started = now;
		boot_clock_set = 1;
	}
	if (*word (PPC_BOOT_RECORD) || (*word (HW_RSTCTRL) & RSTB_CPU) || now - boot_started >= BOOT_LIMIT)
		boot_heads = 0;
	if (!address)
		return boot_heads;
	for (uint32_t i = 0; i < BOOT_DISPLAYS; i++) {
		const BootDisplay *display = &boot_displays[i];
		if (!(boot_heads & (1u << i)) || address != display->address || y >= display->height)
			continue;
		uint32_t dest = address + y * display->pitch * 4;
		volatile uint32_t *out = word (dest);
		/* Until Cafe OS sets up the displays, they read the lowest byte of a pixel as red */
		for (uint32_t x = 0; x < display->width; x++)
			out[x] = __builtin_bswap32 (boot_pixels[x]);
		clean_data (dest, display->width * 4);
		return 1;
	}
	return 0;
}

/* Called with IRQs masked. A selector and its data must not straddle an IOS-BSP access. */
static uint32_t agent_command (uint32_t op, uint32_t address, uint32_t value, uint32_t context)
{
	if ((address & 3) || *word (*word (CURRENT_THREAD) + THREAD_PID) != PID_MCP)
		return 0;
	if (op == KERNEL_BOOT_LINE)
		return boot_line (address, value);
	if (op == KERNEL_GPU_READ || op == KERNEL_GPU_WRITE || op == KERNEL_HOLD_RESET)
		boot_heads = 0;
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
	if (op < KERNEL_READ32 || op > KERNEL_BOOT_LINE)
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
