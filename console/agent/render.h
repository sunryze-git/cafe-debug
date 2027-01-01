/* The crash screen's drawing, free of any console call so that it runs both in IOS-MCP (screen.c)
 * and on the PC (preview.c). Pixels are 32-bit RGBX values. */
#pragma once
#include <stdint.h>

#include "truetype.h"

typedef struct {
	uint32_t *pixels;
	uint32_t pitch, width, height;
} Canvas;

#define GLYPH_WIDTH 8
#define GLYPH_HEIGHT 16

/* font.py: glyphs 0x20 to 0x7e, a byte per row, most significant bit left */
typedef struct {
	uint8_t glyphs[95][GLYPH_HEIGHT];
} Font;

#define FRAME_COUNT 24
#define REPORT_TEXT 0x3000
#define RAW_LINES 12
#define LINE_LENGTH 96
#define NAME_LENGTH 128
#define MODULE_LENGTH 32

typedef enum {
	REPORT_STOPPED,
	REPORT_CRASHED,
	REPORT_MEMORY,
	REPORT_ILLEGAL,
	REPORT_ABORT,
} ReportKind;

typedef struct {
	char function[NAME_LENGTH];
	char module[MODULE_LENGTH];
	uint32_t address, offset;
	int has_offset;
	/* A system library, or a place no module owns */
	int system;
} Frame;

/* In the kernel's report besides r0 to r31: SRR0 is pc, and SRR1 the msr with bits about the exception */
enum { SPECIAL_PC,
       SPECIAL_LR,
       SPECIAL_CTR,
       SPECIAL_CR,
       SPECIAL_MSR,
       SPECIAL_REGISTERS };

typedef struct {
	ReportKind kind;
	/* The address the program touched (memory) or executed (illegal) */
	uint32_t address;
	/* The abort's message, or the kernel's own wording for a crash of no known kind */
	char message[LINE_LENGTH];
	char program[LINE_LENGTH];
	uint32_t core, process;
	char uptime[9];
	uint32_t registers[32], special[SPECIAL_REGISTERS];
	int has_registers;
	/* Where SRR0 points */
	Frame crash;
	int has_crash;
	/* The crash site first, then the stack trace; frames of address 0 are left out */
	Frame frames[FRAME_COUNT];
	int frame_count;
	uint32_t frame_total;
	/* For reports without a thread context: the last lines before the fatal error */
	char raw[RAW_LINES][LINE_LENGTH];
	int raw_count;
} CrashReport;

/* Parses the kernel's report from syslog text that holds MCP's "COS encountered unrecoverable error"
 * and may go on after it */
void parse_report (const char *text, uint32_t length, CrashReport *report);

/* The screens use the console's own font, or with outlines 0 the built-in one */
void draw_crash_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const CrashReport *report);

/* pc, lr and sp, then r0 to r12. pc is as saved, past the instruction that faulted. */
enum { FAULT_PC,
       FAULT_LR,
       FAULT_SP,
       FAULT_R0,
       FAULT_REGISTERS = FAULT_R0 + 13 };

/* IOS_Panic keeps at most 127 characters */
#define PANIC_MESSAGE 128

/* An IOSU thread the kernel stopped after a fault or a call of IOS_Panic. For a fault, the kernel keeps neither the fault's kind nor its
 * address, except that an illegal instruction leaves a trace in the registers (fault.c). */
typedef struct {
	uint32_t process, thread;
	uint32_t registers[FAULT_REGISTERS];
	/* An illegal instruction, and its address */
	int illegal;
	uint32_t instruction;
	/* The fault was in the kernel, during a system call of the thread */
	int in_kernel;
	/* A call of IOS_Panic, and its message */
	int panicked;
	char message[PANIC_MESSAGE];
	/* The agent's own thread, by name, or 0 */
	const char *agent_thread;
	/* All the threads stopped so far, this one included */
	uint32_t stopped;
	/* IOS-BSP is among them, so the agent cannot read POWER and EJECT */
	int no_buttons;
} FaultReport;

void draw_fault_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const FaultReport *report);

/* Writes the report as log lines, at most FAULT_TEXT bytes, and returns their length */
#define FAULT_TEXT 704
uint32_t write_fault_text (const FaultReport *report, char *out);

/* With a sink the canvas holds just one scanline. A zero return stops the frame immediately. */
typedef int (*LogSink) (const Canvas *canvas, uint32_t y);
int draw_log_screen (const Canvas *canvas, const Font *font, const char *text, uint32_t length, LogSink sink);
