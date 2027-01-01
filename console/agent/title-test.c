/* Which title changes open slot A for the log, from the lines a console prints. */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "title.c"

static TitleFollower follower;

static TitleState say (const char *text)
{
	while (*text)
		title_follow (&follower, *text++);
	return follower.state;
}

#define PREPARE(id) "00;00;19;113: DIAG:Issued KiPrepareTitleAsync(0x" id ")\n"
#define LOST(n) "00;00;19;696: ------------------PROCESS " #n " LOST FOREGROUND--------------------\n"
#define GAIN(n) "00;00;19;696: ------------------PROCESS " #n " GAIN FOREGROUND--------------------\r\n"
#define RESULT(id) \
	"00;00;19;113: DIAG:Result PrepareTitle(0xFFFFFFFFFFFFFFFD) came back with cosxml(0x" id ")\n"
#define MENU PREPARE ("FFFFFFFFFFFFFFFD")
#define GAME PREPARE ("000500101004E100")

static void start (void)
{
	memset (&follower, 0, sizeof follower);
}

static void open_slot (void)
{
	start ();
	assert (say (GAIN (5) MENU LOST (5)) == TITLE_CLOSED);
	assert (say ("00;00;19;696: KiCblRegisterBlocks() completed with status 0:-4.\n" GAIN (1)) == TITLE_OPEN);
}

/* Random log text against one rule: after anything that ends a change or needs the slot, only a whole new handoff
 * allows drawing again. The worker can also drop what was read at any character, and the rest of that line is no
 * part of a new handoff. */
static void any_order (void)
{
	enum { PREPARED,
	       HOME_LOST,
	       ROOT_GAIN,
	       TEXT,
	       END,
	       FORBIDS };
	static const char *const pieces[] = {
		"DIAG:Issued KiPrepareTitleAsync(0x000500101004E100)",
		"-PROCESS 5 LOST FOREGROUND-",
		"-PROCESS 1 GAIN FOREGROUND-",
		"00;00;19;696: some other text ",
		"\n",
		"-PROCESS 1 LOST FOREGROUND-",
		"DIAG: SetFG(7)",
		"COS encountered unrecoverable error",
		"-PROCESS 15 GAIN FOREGROUND-",
		"-PROCESS 5 GAIN FOREGROUND-",
		"-PROCESS 15 LOST FOREGROUND-",
		"-PROCESS 1 GA",
		"DIAG:Issued KiPrepareTitleAsync(0x000500301001210A)",
		"DIAG:Issued KiPrepareTitleAsync(0x0005003",
		"DIAG:Result PrepareTitle(0x0000000000000000) came back with cosxml(0x000500301001210A)",
		"came back with cosxml(0x00050010",
	};
	const unsigned count = sizeof pieces / sizeof pieces[0];
	uint64_t seed = 1;
	unsigned drew = 0;
	for (unsigned run = 0; run < 400000; run++) {
		start ();
		unsigned handoff = 0, dropped = 0;
		for (unsigned step = 0; step < 24; step++) {
			seed = seed * 6364136223846793005 + 1442695040888963407;
			unsigned random = seed >> 33, piece = random % count;
			/* Mostly the lines of a real change, each on its own, or nothing here would ever draw */
			if (random / count % 4)
				piece = step % 2 ? END : handoff < 3 ? handoff
								     : TEXT;
			unsigned length = strlen (pieces[piece]), drop = random % 7 ? length : random / 7 % length;
			for (unsigned i = 0; i < length; i++) {
				if (i == drop) {
					title_forget (&follower);
					handoff = 0;
					dropped = follower.length > 0;
				}
				title_follow (&follower, pieces[piece][i]);
			}
			if (piece == END)
				dropped = 0;
			else if (piece >= FORBIDS || dropped)
				handoff = 0;
			else if (piece == PREPARED)
				handoff = handoff < 3 ? 1 : handoff;
			else if (piece < TEXT)
				handoff = piece == handoff ? handoff + 1 : 0;
			assert (!title_may_draw (&follower) || handoff >= 3);
			drew += title_may_draw (&follower);
		}
	}
	assert (drew > 100000);
}

int main (void)
{
	any_order ();
	/* Back to the Menu: root prepares it again while it has the screen */
	open_slot ();
	assert (say ("00:00:20:358: MCP: Preparing men.rpx\n" MENU) == TITLE_OPEN);
	assert (say (RESULT ("0005001010040100")) == TITLE_OPEN);
	assert (say (LOST (1)) == TITLE_CLOSED);
	assert (say ("00;00;21;827: DIAG:+Loader(1, 7)\n00;00;22;067: DIAG: SetFG(7)\n") == TITLE_CLOSED);
	assert (say (GAIN (2)) == TITLE_CLOSED && !follower.handoff);

	/* A program started from the Menu: the kernel prints only the result */
	start ();
	assert (say (LOST (2) GAIN (5) RESULT ("0005000010143500") LOST (5)) == TITLE_CLOSED);
	assert (say (GAIN (1)) == TITLE_OPEN);
	/* The first program after power-on is prepared once root already has the screen */
	start ();
	assert (say (GAIN (5) LOST (5) GAIN (1) RESULT ("000500101004E100") LOST (1) GAIN (15)) == TITLE_CLOSED);
	/* The result has the last word on what the request asked for */
	start ();
	assert (say (GAIN (5) MENU RESULT ("000500301001210A") LOST (5) GAIN (1)) == TITLE_CLOSED);

	/* Root prepares an applet, a stop shares its line with a preparation, or comes before root has the screen */
	open_slot ();
	assert (say (PREPARE ("000500301001210A")) == TITLE_CLOSED);
	open_slot ();
	assert (say ("DIAG:Issued KiPrepareTitleAsync(0xFFFFFFFFFFFFFFFD)DIAG: SetFG(7)\n") == TITLE_CLOSED);
	start ();
	assert (say (GAME LOST (5) "DIAG: SetFG(7)\n" GAIN (1)) == TITLE_CLOSED);

	/* The title's own line is enough to stop, and so is SetFG while root still seems to have the screen */
	open_slot ();
	assert (say ("00;00;22;067: DIAG: SetFG(7)\n") == TITLE_CLOSED);
	open_slot ();
	assert (say (GAIN (15)) == TITLE_CLOSED);
	open_slot ();
	assert (say ("00;00;20;000: COS encountered unrecoverable error...\n") == TITLE_CLOSED);
	open_slot ();
	assert (say ("------------------PROCESS 1 GA00:00:20:000: MCP: x\n") == TITLE_CLOSED);

	/* HOME opens over a game and closes again: slot A has the paused game's picture */
	start ();
	assert (say (GAME LOST (1) GAIN (15) LOST (15) GAIN (5) LOST (5) GAIN (15)) == TITLE_CLOSED);
	assert (say (LOST (15) GAIN (5) LOST (5) GAIN (1)) == TITLE_CLOSED);

	/* HOME starts an applet, which may come through root, and the game stays suspended */
	start ();
	assert (say (GAIN (5) PREPARE ("000500301001210A") LOST (5) GAIN (1)) == TITLE_CLOSED);
	assert (say (LOST (1) GAIN (8)) == TITLE_CLOSED);
	start ();
	assert (say (GAIN (5) GAME LOST (5) GAIN (8) LOST (8) GAIN (1)) == TITLE_CLOSED);

	/* A preparation that is cut short or of an unknown kind says nothing about who needs the slot */
	const char *unsure[] = { "DIAG:Issued KiPrepareTitleAsync(0x0005003\n", "DIAG:Issued KiPrepareTitleAsync(0x00050000\n",
				 "DIAG:Issued KiPrepareTitleAsync(0x000500001010xyz0)\n", PREPARE ("0005003010012100"),
				 PREPARE ("000500301001210A"), "DIAG:Issued KiPrepareTitleAsync(0x000500101004E100\n",
				 RESULT ("000500301001210A"), "DIAG:Result PrepareTitle(0x0) came back with cosxml(0x0005001\n" };
	for (unsigned i = 0; i < sizeof unsure / sizeof unsure[0]; i++) {
		start ();
		say (GAIN (5));
		say (unsure[i]);
		assert (say (LOST (5) GAIN (1)) == TITLE_CLOSED);
		/* Nor may an earlier title's permission outlive it, whichever side of HOME's release it is on */
		start ();
		say (GAIN (5) GAME LOST (5));
		say (unsure[i]);
		assert (say (GAIN (1)) == TITLE_CLOSED);
	}
	start ();
	assert (say (GAIN (5) PREPARE ("0005000010101234") LOST (5) GAIN (1)) == TITLE_OPEN);

	/* The rest of a title change that began without HOME */
	start ();
	assert (say (LOST (5) GAIN (1)) == TITLE_CLOSED);
	assert (say (GAME LOST (15) GAIN (1)) == TITLE_CLOSED);

	/* Nothing happens before the end of a line, and a long line does not overflow */
	start ();
	say (GAIN (5) MENU LOST (5));
	assert (say ("------------------PROCESS 1 GAIN FOREGROUND------") == TITLE_CLOSED);
	assert (say ("\n") == TITLE_OPEN);
	for (unsigned i = 0; i < 5000; i++)
		title_follow (&follower, '-');
	assert (follower.length < TITLE_LINE && say ("\n") == TITLE_OPEN);
	/* Text without an end runs into the line that matters, at every distance */
	const char *stop[] = { "DIAG: SetFG(7)", "-PROCESS 15 GAIN FOREGROUND", "COS encountered unrecoverable error" };
	for (unsigned i = 0; i < 3; i++)
		for (unsigned before = 0; before < 3 * TITLE_LINE; before++)
			for (unsigned tail = 0; tail <= 2 * TITLE_LINE; tail += TITLE_LINE) {
				open_slot ();
				for (unsigned n = 0; n < before; n++)
					title_follow (&follower, 'x');
				assert (title_may_draw (&follower));
				say (stop[i]);
				assert (!title_may_draw (&follower));
				for (unsigned n = 0; n < tail; n++)
					title_follow (&follower, 'x');
				assert (!title_may_draw (&follower));
				assert (say ("\n") == TITLE_CLOSED);
			}
	/* The same for an applet's preparation */
	for (unsigned before = 0; before < 3 * TITLE_LINE; before++) {
		start ();
		say (GAIN (5) GAME);
		for (unsigned n = 0; n < before; n++)
			title_follow (&follower, 'x');
		say (PREPARE ("000500301001210A"));
		assert (say (LOST (5) GAIN (1)) == TITLE_CLOSED);
	}
	/* What was refused in a line that overflows stays refused, whatever its end says */
	for (unsigned between = 0; between < 3 * TITLE_LINE; between++) {
		const char *refused[] = { "DIAG: SetFG(7)", "DIAG:Issued KiPrepareTitleAsync(0x000500301001210A)" };
		for (unsigned i = 0; i < 2; i++) {
			start ();
			say (GAIN (5));
			say (refused[i]);
			for (unsigned n = 0; n < between; n++)
				title_follow (&follower, 'x');
			say (GAME);
			assert (say (LOST (5) GAIN (1)) == TITLE_CLOSED);
			assert (say (GAIN (5) GAME LOST (5) GAIN (1)) == TITLE_OPEN);
		}
	}
	/* A result that ends anywhere before its ID is whole */
	const char whole[] = "DIAG:Result PrepareTitle(0x000500301001210A) came back with cosxml(0x000500101004E100)";
	for (unsigned length = sizeof "DIAG:Result PrepareTitle" - 1; length < sizeof whole; length++) {
		start ();
		say (GAIN (5) GAME LOST (5));
		for (unsigned n = 0; n < length; n++)
			title_follow (&follower, whole[n]);
		assert (say ("\n" GAIN (1)) == TITLE_CLOSED);
		start ();
		say (GAIN (5));
		for (unsigned n = 0; n < length; n++)
			title_follow (&follower, whole[n]);
		assert (say ("\n" LOST (5) GAIN (1)) == (length == sizeof whole - 1 ? TITLE_OPEN : TITLE_CLOSED));
		start ();
		say (GAIN (5));
		for (unsigned n = 0; n < length; n++)
			title_follow (&follower, whole[n]);
		assert (say (GAME LOST (5) GAIN (1)) == TITLE_CLOSED);
	}

	/* An applet's request that runs into another title's result */
	start ();
	say (GAIN (5) "DIAG:Issued KiPrepareTitleAsync(0x000500301001210A) came back with cosxml(0x000500101004E100)\n");
	assert (say (LOST (5) GAIN (1)) == TITLE_CLOSED);

	/* What was read is dropped inside a line: the rest of the line does not count */
	const char *lines[] = { MENU, RESULT ("000500101004E100"), LOST (5), GAIN (1) };
	for (unsigned line = 0; line < 4; line++) {
		for (unsigned drop = 0; lines[line][drop]; drop++) {
			start ();
			say (GAIN (5));
			for (unsigned i = line < 2 ? line : 0; i < 4; i++) {
				if (i == 1 && line != 1)
					continue;
				for (unsigned n = 0; lines[i][n]; n++) {
					if (i == line && n == drop)
						title_forget (&follower);
					title_follow (&follower, lines[i][n]);
				}
			}
			assert (title_may_draw (&follower) == (line < 2 && !drop));
			assert (say (GAIN (5) GAME LOST (5) GAIN (1)) == TITLE_OPEN);
		}
	}

	/* An ordinary long line changes nothing */
	start ();
	say (GAIN (5) GAME);
	for (unsigned i = 0; i < 500; i++)
		title_follow (&follower, 'x');
	assert (say ("\n" LOST (5) GAIN (1)) == TITLE_OPEN);
	puts ("title changes: Menu, program, HOME, applet, garbled and long lines passed");
	return 0;
}
