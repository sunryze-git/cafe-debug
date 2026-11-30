#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <coreinit/debug.h>
#include <coreinit/exception.h>
#include <coreinit/filesystem.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <mocha/mocha.h>
#include <sysapp/launch.h>
#include <vpad/input.h>
#include <whb/log.h>
#include <whb/log_console.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

extern void demo_null_read (void);
extern void demo_bad_instruction (void);
extern void demo_bad_fetch (void);
extern char demo_null_fault[], demo_null_resume[];

static volatile uint32_t caught_pc, caught_dar, caught_dsisr;
static volatile BOOL catch_enabled;

static const struct {
	const char *name;
	const char *detail;
	OSFatalErrorMessageType message_type;
	uint32_t default_code;
	char volume[8];
	FSVolumeState volume_state;
} actions[] = {
	{ "Catch null read, then request Menu", "Controlled callback test; no game recovery claim.", 0, 0, "", 0 },
	{ "Unhandled null read (DSI)", "Reads address 4, like a null object member.", 0, 0, "", 0 },
	{ "Invalid instruction fetch (ISI)", "Branches to address zero.", 0, 0, "", 0 },
	{ "Illegal instruction (Program)", "Executes a zero instruction word.", 0, 0, "", 0 },
	{ "OSPanic", "Logs a panic and halts through Cafe OS.", 0, 0, "", 0 },
	{ "OSFatal text screen", "Displays a demo message, then panics.", 0, 0, "", 0 },
	{ "Unknown selector 0", "Selector 0; its rendered behavior is unverified.", OS_FATAL_ERROR_UNKOWN, 1600101, "", 0 },
	{ "General system error", "Requests the general fatal-error message.", OS_FATAL_ERROR_GENERAL, 1600101, "", 0 },
	{ "Storage corruption (unspecified)", "Requests the unspecified corruption message.", OS_FATAL_ERROR_CORRUPTION, 1602200, "", 0 },
	{ "Fatal system or USB error", "Requests the combined system/USB fatal message.", OS_FATAL_ERROR_FATAL_SYSTEM_OR_USB, 1602200, "", 0 },
	{ "Internal storage (SLC) corruption", "Requests the internal-storage corruption message.", OS_FATAL_ERROR_CORRUPTION_SLC, 1602200, "", 0 },
	{ "USB storage corruption", "Requests the USB-storage corruption message.", OS_FATAL_ERROR_CORRUPTION_USB, 1602200, "", 0 },
	{ "Storage removed", "Requests the storage-removed message.", OS_FATAL_ERROR_STORAGE_REMOVED, 1602200, "", 0 },
	{ "Disc removed", "Requests the disc-removed message.", OS_FATAL_ERROR_DISC_REMOVED, 1602200, "", 0 },
	{ "Disc corruption", "Requests the disc-corruption message.", OS_FATAL_ERROR_CORRUPTION_DISC, 1602200, "", 0 },
	{ "Write-protected media", "Requests the write-protected media message.", OS_FATAL_ERROR_WRITE_PROTECT, 1602200, "", 0 },
	{ "Disc media error 160-1400", "Firmware uses type 10 for optical media state 4.", (OSFatalErrorMessageType) 10, 1601400, "", 0 },
	{ "Disc media error 160-1401", "Firmware uses type 10 for optical media state 5.", (OSFatalErrorMessageType) 10, 1601401, "", 0 },
	{ "Disc media error 160-1402", "Firmware uses type 10 for optical media state 6.", (OSFatalErrorMessageType) 10, 1601402, "", 0 },
	{ "MLC media error 160-0103", "Native type 2, MLC volume, media-error state.", OS_FATAL_ERROR_CORRUPTION, 1600103, "mlc", FS_VOLUME_STATE_MEDIA_ERROR },
	{ "SLC media error 160-0104", "Native type 2, SLC volume, media-error state.", OS_FATAL_ERROR_CORRUPTION, 1600104, "slc", FS_VOLUME_STATE_MEDIA_ERROR },
	{ "USB media error 160-0105", "Native type 2, USB volume, media-error state.", OS_FATAL_ERROR_CORRUPTION, 1600105, "usb", FS_VOLUME_STATE_MEDIA_ERROR },
	{ "Disc media error 160-0108", "Native type 2, disc volume, media-error state.", OS_FATAL_ERROR_CORRUPTION, 1600108, "odd", FS_VOLUME_STATE_MEDIA_ERROR },
	{ "MLC data corrupted 160-0103", "Native type 2, MLC volume, data-corrupted state.", OS_FATAL_ERROR_CORRUPTION, 1600103, "mlc", FS_VOLUME_STATE_DATA_CORRUPTED },
	{ "SLC data corrupted 160-0104", "Native type 2, SLC volume, data-corrupted state.", OS_FATAL_ERROR_CORRUPTION, 1600104, "slc", FS_VOLUME_STATE_DATA_CORRUPTED },
	{ "USB data corrupted 160-0105", "Native type 2, USB volume, data-corrupted state.", OS_FATAL_ERROR_CORRUPTION, 1600105, "usb", FS_VOLUME_STATE_DATA_CORRUPTED },
	{ "Disc data corrupted 160-0108", "Native type 2, disc volume, data-corrupted state.", OS_FATAL_ERROR_CORRUPTION, 1600108, "odd", FS_VOLUME_STATE_DATA_CORRUPTED },
	{ "Loader general error 160-2200", "Native loader request: general, code 160-2200.", OS_FATAL_ERROR_GENERAL, 1602200, "", 0 },
	{ "Loader general error 160-3201", "Native loader request: general, code 160-3201.", OS_FATAL_ERROR_GENERAL, 1603201, "", 0 },
	{ "Loader general error 160-2202", "Native loader request: general, code 160-2202.", OS_FATAL_ERROR_GENERAL, 1602202, "", 0 },
	{ "Loader corruption 160-2203", "Native loader request: corruption, 160-2203.", OS_FATAL_ERROR_CORRUPTION, 1602203, "", 0 },
	{ "Loader disc error 160-3204", "Native loader request: disc category, 160-3204.", OS_FATAL_ERROR_CORRUPTION_DISC, 1603204, "", 0 },
	{ "Loader USB error 160-4205", "Native loader request: USB category, 160-4205.", OS_FATAL_ERROR_CORRUPTION_USB, 1604205, "", 0 },
	{ "System launch error 160-0106", "Native MCP-result fatal: general, 160-0106.", OS_FATAL_ERROR_GENERAL, 1600106, "", 0 },
	{ "Debug fatal error 000-0002", "Native user/kernel debug fatal request: code 2.", OS_FATAL_ERROR_GENERAL, 2, "", 0 },
};
#define ACTION_COUNT (sizeof actions / sizeof actions[0])
#define FIRST_FATAL 6u
#define PAGE_ROWS 8u

static uint32_t fatal_code;
static BOOL editing_code;

#ifndef CAFE_CAUGHT_TEST
static unsigned code_digit;

static void select_action (unsigned *selected, unsigned next)
{
	*selected = next;
	fatal_code = actions[next].default_code;
}

static void change_code_digit (BOOL increase)
{
	static const uint32_t places[] = { 1000000, 100000, 10000, 1000, 100, 10, 1 };
	uint32_t place = places[code_digit];
	uint32_t old = fatal_code / place % 10;
	uint32_t next = (old + (increase ? 1 : 9)) % 10;
	fatal_code = fatal_code - old * place + next * place;
}
#endif

static BOOL catch_null (OSContext *context)
{
	/* Only this prepared instruction has a valid continuation. */
	if (!catch_enabled || context->srr0 != (uint32_t) demo_null_fault || context->dar != 4)
		return FALSE;
	caught_pc = context->srr0;
	caught_dar = context->dar;
	caught_dsisr = context->dsisr;
	context->srr0 = (uint32_t) demo_null_resume;
	catch_enabled = FALSE;
	return TRUE;
}

static BOOL prepare_reset (void)
{
	MochaUtilsStatus status = Mocha_InitLibrary ();
	if (status != MOCHA_RESULT_SUCCESS) {
		OSReport ("cafe-crash: Mocha init failed: %d\n", status);
		return FALSE;
	}
	uint32_t mode = 1;
	int32_t result = -1;
	status = Mocha_IOSUCallSVC (0x75, &mode, 1, &result);
	Mocha_DeInitLibrary ();
	OSReport ("cafe-crash: SetPanicBehavior(1): status=%d result=%d\n", status, result);
	return status == MOCHA_RESULT_SUCCESS && result >= 0;
}

static BOOL run_action (unsigned selected)
{
	OSReport ("cafe-crash: executing %u: %s\n", selected, actions[selected].name);
	switch (selected) {
	case 0: {
		uint32_t affinity = OSGetThreadAffinity (OSGetCurrentThread ());
		if (affinity != 1 && affinity != 2 && affinity != 4) {
			OSReport ("cafe-crash: caught test needs a single-core thread, affinity=%x\n", affinity);
			return FALSE;
		}
		caught_pc = caught_dar = caught_dsisr = 0;
		OSExceptionCallbackFn previous = OSSetExceptionCallbackEx (
			OS_EXCEPTION_MODE_THREAD, OS_EXCEPTION_TYPE_DSI, catch_null);
		catch_enabled = TRUE;
		demo_null_read ();
		catch_enabled = FALSE;
		OSSetExceptionCallbackEx (OS_EXCEPTION_MODE_THREAD, OS_EXCEPTION_TYPE_DSI, previous);
		OSReport ("cafe-crash: callback pc=%08x dar=%08x dsisr=%08x\n",
			  caught_pc, caught_dar, caught_dsisr);
		return caught_pc == (uint32_t) demo_null_fault && caught_dar == 4;
	}
	case 1:
		demo_null_read ();
		break;
	case 2:
		demo_bad_fetch ();
		break;
	case 3:
		demo_bad_instruction ();
		break;
	case 4:
		OSPanic (__FILE__, __LINE__, "Cafe crash laboratory: intentional panic");
		break;
	case 5:
		OSFatal ("Cafe crash laboratory\nIntentional OSFatal demo.");
		break;
	default: {
		OSFatalError error;
		memset (&error, 0, sizeof error);
		error.messageType = actions[selected].message_type;
		error.errorCode = fatal_code;
		error.processId = OSGetUPID ();
		error.internalErrorCode = 0x44454d4f;
		error.line = __LINE__;
		snprintf (error.functionName, sizeof error.functionName, "CafeCrashDemo");
		if (actions[selected].volume[0]) {
			/* Native filesystem fatal requests carry this diagnostic payload. */
			memcpy ((uint8_t *) &error + 0x54, &actions[selected].volume_state, 4);
			memcpy ((uint8_t *) &error + 0x58, actions[selected].volume, 8);
		}
		OSReport ("cafe-crash: fatal request type=%u code=%u\n", error.messageType, error.errorCode);
		OSSendFatalError (&error, "CafeCrashDemo", error.line);
		break;
	}
	}
	OSReport ("cafe-crash: fault action unexpectedly returned\n");
	return FALSE;
}

static void show_menu (unsigned selected, BOOL armed, const char *status)
{
	BOOL fatal = selected >= FIRST_FATAL;
	unsigned start = fatal ? FIRST_FATAL : 0;
	unsigned count = fatal ? ACTION_COUNT - FIRST_FATAL : FIRST_FATAL;
	unsigned page = (selected - start) / PAGE_ROWS;
	unsigned first = start + page * PAGE_ROWS;
	OSReport ("cafe-crash: selection=%u armed=%d editing=%d code=%u status=%s\n",
		  selected, armed, editing_code, fatal_code, status);
	/* Replace all 16 lines in libwhb's console ring on each change. */
	WHBLogPrintf ("%s [%u/%u]", fatal ? "CAFE FATAL SCREENS" : "CPU EXCEPTIONS / PANICS",
		      page + 1, (count + PAGE_ROWS - 1) / PAGE_ROWS);
	for (unsigned row = 0; row < PAGE_ROWS; row++) {
		unsigned i = first + row;
		if (i >= start + count)
			WHBLogPrint ("");
		else if (fatal)
			WHBLogPrintf ("%s %02u %s", i == selected ? ">" : " ", actions[i].message_type, actions[i].name);
		else
			WHBLogPrintf ("%s %s", i == selected ? ">" : " ", actions[i].name);
	}
	WHBLogPrint (actions[selected].detail);
	if (fatal)
		WHBLogPrintf ("Code: %03u-%04u%s", fatal_code / 10000, fatal_code % 10000,
			      armed ? "   CONFIRM THIS ERROR" : "");
	else
		WHBLogPrint ("CPU tests are separate from fatal-process screens.");
#ifdef CAFE_CAUGHT_TEST
	WHBLogPrint ("Automatic caught-null test only. +: Menu");
	WHBLogPrint ("");
#else
	if (editing_code) {
		WHBLogPrintf ("Edit digit %u/7: Left/Right move, Up/Down change", code_digit + 1);
		WHBLogPrint ("A: save code    B: discard changes");
	} else if (armed) {
		WHBLogPrint ("X: RUN SELECTED ERROR    B: cancel");
		WHBLogPrint ("Screen and code locked. +: Menu");
	} else {
		WHBLogPrint ("Up/Down: select  Left/Right: page  L/R: section");
		WHBLogPrint (fatal ? "Y: code  X: preset  A: arm  +: Menu" : "A: arm    +: Menu");
	}
#endif
	WHBLogPrint ("Screens are requested. A restart may be needed.");
	WHBLogPrint ("Fatal screens do not create actual storage faults.");
	WHBLogPrint (status);
}

static BOOL perform_action (unsigned selected, const char **status)
{
	if (!prepare_reset ()) {
		*status = "Blocked: could not enable reset-on-panic.";
	} else if (run_action (selected)) {
		*status = "Caught the prepared fault. Requesting Menu...";
		OSReport ("cafe-crash: caught fault; requesting Menu\n");
		WHBLogPrint ("cafe-crash: caught fault; requesting Menu");
		SYSLaunchMenu ();
		return TRUE;
	} else {
		*status = "Action returned; see system log.";
	}
	return FALSE;
}

int main (int argc, char **argv)
{
	(void) argc;
	(void) argv;
	WHBProcInit ();
	WHBLogUdpInit ();
	WHBLogConsoleInit ();
	WHBLogConsoleSetColor (0x102030ff);
	unsigned selected = 0;
#ifndef CAFE_CAUGHT_TEST
	select_action (&selected, FIRST_FATAL);
#endif
	BOOL armed = FALSE, leaving = FALSE;
#ifndef CAFE_CAUGHT_TEST
	uint32_t original_code = 0;
#endif
#ifdef CAFE_CAUGHT_TEST
	const char *status = "Automatic caught-null test only, in 3 seconds.";
#else
	const char *status = "Ready. No fault runs automatically.";
#endif
	show_menu (selected, armed, status);
#ifdef CAFE_CAUGHT_TEST
	OSTime test_at = OSGetSystemTime () + OSSecondsToTicks (3);
	BOOL test_started = FALSE;
	OSReport ("cafe-crash: automatic caught-null test only, in 3 seconds\n");
#else
	OSReport ("cafe-crash: menu ready; no automatic fault\n");
#endif
	while (WHBProcIsRunning ()) {
#ifdef CAFE_CAUGHT_TEST
		if (!test_started && !leaving && OSGetSystemTime () >= test_at) {
			test_started = TRUE;
			leaving = perform_action (0, &status);
			show_menu (selected, armed, status);
		}
#endif
		VPADStatus input;
		VPADReadError error;
		int32_t count = VPADRead (VPAD_CHAN_0, &input, 1, &error);
		if (!leaving && count > 0 && error == VPAD_READ_SUCCESS) {
			uint32_t pressed = input.trigger;
			BOOL changed = pressed != 0;
			if (pressed & VPAD_BUTTON_PLUS) {
				leaving = TRUE;
				SYSLaunchMenu ();
			}
#ifndef CAFE_CAUGHT_TEST
			else if (editing_code) {
				if (pressed & VPAD_BUTTON_B) {
					fatal_code = original_code;
					editing_code = FALSE;
				} else if (pressed & VPAD_BUTTON_A) {
					editing_code = FALSE;
				} else if (pressed & (VPAD_BUTTON_LEFT | VPAD_BUTTON_RIGHT)) {
					code_digit = (code_digit + ((pressed & VPAD_BUTTON_LEFT) ? 6 : 1)) % 7;
				} else if (pressed & (VPAD_BUTTON_UP | VPAD_BUTTON_DOWN)) {
					change_code_digit ((pressed & VPAD_BUTTON_UP) != 0);
				}
			} else if (pressed & VPAD_BUTTON_B) {
				armed = FALSE;
			} else if (!armed && (pressed & (VPAD_BUTTON_L | VPAD_BUTTON_R))) {
				select_action (&selected, selected >= FIRST_FATAL ? 0 : FIRST_FATAL);
				status = "Ready. No fault runs automatically.";
			} else if (!armed && (pressed & (VPAD_BUTTON_LEFT | VPAD_BUTTON_RIGHT))) {
				unsigned start = selected >= FIRST_FATAL ? FIRST_FATAL : 0;
				unsigned count = start ? ACTION_COUNT - FIRST_FATAL : FIRST_FATAL;
				unsigned pages = (count + PAGE_ROWS - 1) / PAGE_ROWS;
				unsigned page = ((selected - start) / PAGE_ROWS + ((pressed & VPAD_BUTTON_LEFT) ? pages - 1 : 1)) % pages;
				select_action (&selected, start + page * PAGE_ROWS);
				status = "Ready. No fault runs automatically.";
			} else if (!armed && (pressed & (VPAD_BUTTON_UP | VPAD_BUTTON_DOWN))) {
				unsigned start = selected >= FIRST_FATAL ? FIRST_FATAL : 0;
				unsigned count = start ? ACTION_COUNT - FIRST_FATAL : FIRST_FATAL;
				unsigned next = start + (selected - start + ((pressed & VPAD_BUTTON_UP) ? count - 1 : 1)) % count;
				select_action (&selected, next);
				status = "Ready. No fault runs automatically.";
			} else if (!armed && selected >= FIRST_FATAL && (pressed & VPAD_BUTTON_Y)) {
				original_code = fatal_code;
				code_digit = 0;
				editing_code = TRUE;
			} else if (!armed && selected >= FIRST_FATAL && (pressed & VPAD_BUTTON_X)) {
				fatal_code = actions[selected].default_code;
			} else if (!armed && (pressed & VPAD_BUTTON_A)) {
				armed = TRUE;
			} else if (armed && (pressed & VPAD_BUTTON_X)) {
				armed = FALSE;
				leaving = perform_action (selected, &status);
			}
#endif
			if (changed)
				show_menu (selected, armed, status);
		}
		WHBLogConsoleDraw ();
		OSSleepTicks (OSMillisecondsToTicks (16));
	}
	OSReport ("cafe-crash: ProcUI exit observed\n");
	WHBLogConsoleFree ();
	WHBProcShutdown ();
	return 0;
}
