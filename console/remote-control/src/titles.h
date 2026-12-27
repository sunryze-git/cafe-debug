/* What is installed on the console, what is running, and starting something else */
#pragma once
#include <stdbool.h>
#include <stdint.h>

#define TITLE_NAME_SIZE 256
#define PROGRAM_PATH_SIZE 256

typedef struct {
	uint64_t id;
	uint32_t kind;
} Title;

typedef struct {
	Title *titles;
	uint32_t count;
} TitleList;

void titles_init (void);
/* Games, demos and system programs a user could start, each once. False when the list cannot be read */
bool titles_load (TitleList *list);
void titles_free (TitleList *list);
/* The English name in UTF-8, or the Japanese one, or empty */
void title_name (uint64_t id, char name[TITLE_NAME_SIZE]);
/* The path on the SD card of a running homebrew program, empty for anything else */
void program_path (char path[PROGRAM_PATH_SIZE]);

/* False while the HOME Menu or a system message covers the program */
bool program_in_front (void);

/* These return at once; the running program is then asked to exit. id 0 is the Wii U Menu. The system's functions
 * use memory that a covered program does not have, so call them only when program_in_front. */
void title_start (uint64_t id);
void program_start (const char *path);
