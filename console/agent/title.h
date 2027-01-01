/* Follows a title change in the system log to learn when saved-frame slot A holds a picture nobody else needs. */
#pragma once
#include <stdint.h>

/* Holds the longest line that matters whole: the result of a preparation, after its time stamp */
#define TITLE_LINE 160

typedef enum {
	TITLE_CLOSED,
	/* HOME has released the screen to root: its last picture is saved in slot A and shown */
	TITLE_OPEN,
	/* Only for KERNEL_TITLE_LINE: asks for the state, which the kernel may have closed */
	TITLE_ASK,
	/* Only from KERNEL_TITLE_LINE: what the log said so far no longer counts */
	TITLE_UNSURE,
} TitleState;

/* How much of the handoff from HOME to root the log has shown while the slot is closed */
typedef enum {
	HANDOFF_NONE,
	HANDOFF_PREPARED,
	HANDOFF_HOME_LEFT,
} TitleHandoff;

typedef struct {
	TitleState state;
	TitleHandoff handoff;
	/* What the line said was dropped before its end, so its end does not count either */
	int refused;
	uint32_t length;
	char line[TITLE_LINE];
} TitleFollower;

/* Takes the log's next character. The state only changes at the end of a line. */
void title_follow (TitleFollower *follower, char c);

/* Ends a change, or drops what a new one has shown so far, with the line being read */
void title_forget (TitleFollower *follower);

/* Whether slot A may be drawn on now. An unfinished line that could end the change forbids it. */
int title_may_draw (const TitleFollower *follower);
