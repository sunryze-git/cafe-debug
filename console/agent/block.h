/* The syslog text the screen thread (screen.c) copies and the report it parses from it */
#pragma once
#include "render.h"

#define REPORT_TEXT 0x3000

/* Per display controller (TV, then GamePad): GRPH enable, control, swap control, primary surface
 * address, pitch, and X end << 16 | Y end */
#define TRACE_REGISTERS 6
#define TRACE_RECORDS 64
#define TRACE_LINE 64

/* The registers after a change, the 5 ms step it was seen at, and the syslog line written before it */
typedef struct {
	uint32_t step, ring_offset;
	uint32_t heads[2][TRACE_REGISTERS];
	char line[TRACE_LINE];
} TraceRecord;

_Static_assert (sizeof (TraceRecord) == 8 + 2 * TRACE_REGISTERS * 4 + TRACE_LINE, "TraceRecord is sent as it is");

typedef struct {
	uint32_t count;
	TraceRecord records[TRACE_RECORDS];
} DisplayTrace;

typedef struct {
	CrashReport report;
	uint32_t text_length;
	char text[REPORT_TEXT];
} Block;
