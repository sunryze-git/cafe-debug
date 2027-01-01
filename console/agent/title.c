#include "title.h"

/* What follows text in the line from start on, or 0 */
static const char *after_from (const TitleFollower *follower, uint32_t start, const char *text)
{
	for (; start < follower->length; start++) {
		uint32_t i = 0;
		while (text[i] && start + i < follower->length && follower->line[start + i] == text[i])
			i++;
		if (!text[i])
			return follower->line + start + i;
	}
	return 0;
}

static const char *after (const TitleFollower *follower, const char *text)
{
	return after_from (follower, 0, text);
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

/* The kernel prints the request only for some launches, such as the return to the Menu, and the result for all. Both
 * have the first text. */
static const char preparation[] = "PrepareTitle", request[] = "KiPrepareTitleAsync(";
static const char result[] = "came back with cosxml(", change[] = "-PROCESS ";

/* Whether the line has a preparation or a change of process from text on */
static int says_more (const TitleFollower *follower, const char *text)
{
	uint32_t start = text - follower->line;
	return after_from (follower, start, preparation) || after_from (follower, start, result)
	       || after_from (follower, start, change);
}

void title_forget (TitleFollower *follower)
{
	follower->state = TITLE_CLOSED;
	follower->handoff = HANDOFF_NONE;
	follower->refused = follower->length > 0;
}

/* The kernel prints "PROCESS n LOST FOREGROUND" once GX2 has saved n's last frame. HOME to root while a title
 * is prepared is the one switch whose picture in slot A nobody reads again. HOME needs the slot for the paused
 * game's picture when it opens over a game or starts an applet. Only the expected steps in their order lead to
 * drawing, and any other one starts over. */
static void read_line (TitleFollower *follower)
{
	const char *prepared = after (follower, preparation), *process = after (follower, change);
	const char *asked = after (follower, request), *id = after (follower, result);
	int mixed = asked && id;
	if (!id)
		id = asked;
	if (stops (follower) || mixed || (prepared && after_from (follower, prepared - follower->line, preparation))
	    || ((prepared || id) && process) || (id && says_more (follower, id))
	    || (process && says_more (follower, process))) {
		title_forget (follower);
	} else if (prepared || id) {
		if (!prepared || !id || !starts_with (id, "0x") || !replaces_program (id + 2))
			title_forget (follower);
		else if (follower->state == TITLE_CLOSED)
			follower->handoff = HANDOFF_PREPARED;
	} else if (process) {
		if (follower->handoff == HANDOFF_PREPARED && starts_with (process, "5 LOST FOREGROUND")) {
			follower->handoff = HANDOFF_HOME_LEFT;
		} else if (follower->handoff == HANDOFF_HOME_LEFT && starts_with (process, "1 GAIN FOREGROUND")) {
			follower->handoff = HANDOFF_NONE;
			follower->state = TITLE_OPEN;
		} else {
			title_forget (follower);
		}
	}
}

/* Longer than any text looked for */
#define TITLE_TAIL 32

/* Makes room in a line that has filled the buffer. What cannot be read whole any more counts against drawing. */
static void shorten (TitleFollower *follower)
{
	if (stops (follower) || says_more (follower, follower->line))
		title_forget (follower);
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
	if (follower->refused)
		title_forget (follower);
	else
		read_line (follower);
	follower->refused = 0;
	follower->length = 0;
}

int title_may_draw (const TitleFollower *follower)
{
	return follower->state != TITLE_CLOSED && !stops (follower) && !says_more (follower, follower->line);
}
