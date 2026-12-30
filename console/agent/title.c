#include "title.h"

enum { ROOT = 1,
       HOME = 5 };

/* What follows text in the line, or 0 */
static const char *after (const TitleFollower *follower, const char *text)
{
	for (uint32_t start = 0; start < follower->length; start++) {
		uint32_t i = 0;
		while (text[i] && start + i < follower->length && follower->line[start + i] == text[i])
			i++;
		if (!text[i])
			return follower->line + start + i;
	}
	return 0;
}

static int starts_with (const char *line, const char *text)
{
	while (*text && *line == *text)
		line++, text++;
	return !*text;
}

/* A whole title ID of a game, demo or system application, or of the kernel's own such as the Wii U Menu's. An applet
 * (00050030) runs beside a paused game. */
static int replaces_program (const char *id)
{
	if (!starts_with (id, "00050000") && !starts_with (id, "00050002") && !starts_with (id, "00050010")
	    && !starts_with (id, "FFFFFFFF"))
		return 0;
	uint32_t digits = 0;
	while ((id[digits] >= '0' && id[digits] <= '9') || (id[digits] >= 'A' && id[digits] <= 'F'))
		digits++;
	return digits == 16 && id[digits] == ')';
}

/* SetFG is the kernel's step just before the new title gains the screen, in case that line is garbled */
static int stops (const TitleFollower *follower)
{
	return after (follower, "DIAG: SetFG(") || after (follower, "COS encountered unrecoverable");
}

/* The kernel prints "PROCESS n LOST FOREGROUND" once GX2 has saved n's last frame. HOME to root while a title
 * is prepared is the one switch whose picture in slot A nobody reads again. HOME needs the slot for the paused
 * game's picture when it opens over a game or starts an applet. */
static void read_line (TitleFollower *follower)
{
	const char *text = after (follower, "Issued KiPrepareTitleAsync(0x");
	if (text) {
		follower->prepared = replaces_program (text);
		return;
	}
	if (stops (follower))
		follower->state = TITLE_CLOSED;
	text = after (follower, "-PROCESS ");
	if (!text)
		return;
	uint32_t process = 0;
	while (*text >= '0' && *text <= '9' && process < 100)
		process = process * 10 + *text++ - '0';
	if (starts_with (text, " LOST")) {
		follower->home_left = process == HOME && follower->prepared;
		follower->state = process == ROOT && follower->state == TITLE_OPEN ? TITLE_LEAVING : TITLE_CLOSED;
	} else {
		/* Anything but GAIN is a line this does not know, and closes too */
		int handed_over = starts_with (text, " GAIN") && process == ROOT && follower->home_left;
		follower->state = handed_over && follower->prepared ? TITLE_OPEN : TITLE_CLOSED;
		follower->home_left = 0;
		if (process != ROOT)
			follower->prepared = 0;
	}
}

/* Longer than any text looked for */
#define TITLE_TAIL 32

/* Makes room in a line that has filled the buffer. What cannot be read whole any more counts against drawing. */
static void shorten (TitleFollower *follower)
{
	if (stops (follower) || after (follower, "-PROCESS ") || after (follower, "KiPrepareTitleAsync(")) {
		follower->state = TITLE_CLOSED;
		follower->prepared = follower->home_left = 0;
	}
	for (uint32_t i = 0; i < TITLE_TAIL; i++)
		follower->line[i] = follower->line[follower->length - TITLE_TAIL + i];
	follower->length = TITLE_TAIL;
}

void title_follow (TitleFollower *follower, char c)
{
	if (c != '\n' && c != '\r') {
		if (follower->length == TITLE_LINE - 1)
			shorten (follower);
		follower->line[follower->length++] = c;
		return;
	}
	follower->line[follower->length] = 0;
	read_line (follower);
	follower->length = 0;
}

int title_may_draw (const TitleFollower *follower)
{
	return follower->state != TITLE_CLOSED && !stops (follower) && !after (follower, "-PROCESS ");
}
