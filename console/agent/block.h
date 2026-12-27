/* The syslog text the screen thread (screen.c) copies */
#pragma once
#include "render.h"

#define REPORT_TEXT 0x3000

typedef struct {
	uint32_t text_length;
	char text[REPORT_TEXT];
} Block;
