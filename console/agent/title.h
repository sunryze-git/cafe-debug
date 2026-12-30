/* Follows a title change in the system log to learn when saved-frame slot A holds a picture nobody else needs. */
#pragma once
#include <stdint.h>

/* The words that matter sit well inside this, after the time stamp and the kernel's dashes */
#define TITLE_LINE 96

typedef enum {
	TITLE_CLOSED,
	/* HOME has released the screen to root: its last picture is saved in slot A and shown */
	TITLE_OPEN,
	/* Root has released it too, and the new title comes next */
	TITLE_LEAVING,
	/* Only for KERNEL_TITLE_LINE: asks for the state, which its time limit may have closed */
	TITLE_ASK,
} TitleState;

typedef struct {
	TitleState state;
	int prepared, home_left;
	uint32_t length;
	char line[TITLE_LINE];
} TitleFollower;

/* Takes the log's next character. The state only changes at the end of a line. */
void title_follow (TitleFollower *follower, char c);

/* Whether slot A may be drawn on now. An unfinished line that could end the change forbids it. */
int title_may_draw (const TitleFollower *follower);
