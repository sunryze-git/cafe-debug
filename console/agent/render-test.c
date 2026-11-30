#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "render.h"

static const char memory_cause[] =
	"00;36;18;546: Core1: Instruction at 0x01032314 (from SRR0) invalid access of 0xE2800000 (value from DAR)\r";
static const char context[] =
	"00;36;18;547: --Proc15-Core1--------- OSContext 0x100457E0 ----\r"
	"00;36;18;547: SRR0  = 0x01032314 coreinit.rpl|__OSClearCopyData+0x20\r";

static int check (const char *text, ReportKind kind, uint32_t address)
{
	CrashReport report;
	parse_report (text, strlen (text), &report);
	if (report.kind != kind || report.address != address) {
		fprintf (stderr, "expected kind %u address %08x; got kind %u address %08x (%s)\n",
			 kind, address, report.kind, report.address, report.message);
		return 1;
	}
	return 0;
}

int main (int argc, char **argv)
{
	char text[4096];
	snprintf (text, sizeof text, "%s%s%s", memory_cause,
		  "00;36;18;547: ***\r"
		  "00;36;18;547: *** Illegal access of Foreground Bucket (0xE0000000 - 0xE4000000)\r"
		  "00;36;18;547: *** while current process is in Background.\r"
		  "00;36;18;547: ***\r",
		  context);
	if (check (text, REPORT_MEMORY, 0xe2800000))
		return 1;
	snprintf (text, sizeof text, "%s%sunclassified failure\r%s", memory_cause, context, context);
	if (check (text, REPORT_CRASHED, 0))
		return 1;
	snprintf (text, sizeof text, "%s00;36;18;548: COS encountered unrecoverable error\r"
				     "unclassified failure\r%s",
		  memory_cause, context);
	/* The first marker ends the report, so a following context is not part of it. */
	if (check (text, REPORT_STOPPED, 0))
		return 1;
	if (argc == 2) {
		FILE *file = fopen (argv[1], "rb");
		if (!file)
			return 1;
		fseek (file, 0, SEEK_END);
		long length = ftell (file);
		rewind (file);
		if (length < 0 || length > 0x100000)
			return 1;
		char *capture = calloc ((size_t) length + 1, 1);
		if (!capture || fread (capture, 1, length, file) != (size_t) length)
			return 1;
		fclose (file);
		int result = check (capture, REPORT_MEMORY, 0xe2800000);
		free (capture);
		if (result)
			return result;
	}
	puts ("crash cause diagnostics passed");
	return 0;
}
