/* The crash screen, white on black as the console's own error screens (docs/design.md): the kind of crash and its
 * cause, the stack trace beside the registers, and a line at the bottom with the program and what the
 * buttons do. Integer only and without library calls, since the IOS-MCP build links nothing: divisions are by
 * constants, or go through divide(). At -Os, GCC still calls __aeabi_idiv for some constant divisors (/7, /40
 * in a loop), so the IOS-MCP link fails when one appears. */
#include "render.h"
#include "demangle.h"

#define RGB(r, g, b) (((uint32_t) (r) << 24) | ((uint32_t) (g) << 16) | ((uint32_t) (b) << 8) | 0xff)

#define BACKGROUND RGB (0x00, 0x00, 0x00)
#define RULE RGB (0x40, 0x40, 0x40)
#define HIGHLIGHT RGB (0x33, 0x33, 0x33)
#define TEXT RGB (0xff, 0xff, 0xff)
#define MUTED RGB (0xa0, 0xa0, 0xa0)

/* Coordinates are designed for 1080 lines and scaled to the canvas */
#define S(n) ((uint32_t) (n) * canvas->height / 1080)

static uint32_t divide (uint32_t n, uint32_t d)
{
	uint32_t q = 0;
	for (int bit = 31; bit >= 0; bit--)
		if ((n >> bit) >= d) {
			n -= d << bit;
			q |= 1u << bit;
		}
	return q;
}

static void fill_rect (const Canvas *canvas, int32_t x0, int32_t y0, int32_t x1, int32_t y1, uint32_t color)
{
	if (x0 < 0)
		x0 = 0;
	if (y0 < 0)
		y0 = 0;
	if (x1 > (int32_t) canvas->width)
		x1 = canvas->width;
	if (y1 > (int32_t) canvas->height)
		y1 = canvas->height;
	for (int32_t y = y0; y < y1; y++) {
		uint32_t *row = canvas->pixels + y * canvas->pitch;
		for (int32_t x = x0; x < x1; x++)
			row[x] = color;
	}
}

typedef struct {
	int32_t x0, y0, x1, y1;
} Box;

/* Letters of the console's own font at size pixels in lines of the given height, or without outlines those of
 * Spleen, each pixel drawn scale times as large */
typedef struct {
	const Font *font;
	uint32_t scale;
	TrueType *outlines;
	uint32_t size, line;
} Style;

/* Of a letter, or of the widest digit */
static uint32_t letter_width (const Style *style, char c)
{
	return style->outlines ? truetype_advance (style->outlines, c, style->size) : GLYPH_WIDTH * style->scale;
}

static uint32_t digit_width (const Style *style)
{
	return letter_width (style, '0');
}

static uint32_t line_height (const Style *style)
{
	return style->outlines ? style->line : GLYPH_HEIGHT * style->scale;
}

static uint32_t text_width (const Style *style, const char *text)
{
	uint32_t width = 0;
	while (*text)
		width += letter_width (style, *text++);
	return width;
}

/* weight runs from 0 (under) to 255 (over) */
static uint32_t blend (uint32_t under, uint32_t over, uint32_t weight)
{
	if (weight == 255)
		return over;
	uint32_t result = 0xff;
	for (int shift = 8; shift < 32; shift += 8) {
		uint32_t a = (under >> shift) & 0xff, b = (over >> shift) & 0xff;
		result |= ((a * (256 - weight) + b * weight) >> 8) << shift;
	}
	return result;
}

static void draw_outline (const Canvas *canvas, const Style *style, int32_t x, int32_t y, char c, uint32_t color)
{
	LetterBox box;
	const uint8_t *cached = truetype_cached (style->outlines, c, style->size, &box);
	if (!cached && !truetype_letter (style->outlines, c, style->size, &box))
		return;
	uint8_t drawn[TRUETYPE_MOST_WIDTH];
	x += box.left;
	/* The baseline is 13/16 down the line */
	y += ((style->line * 13) >> 4) + box.top;
	for (int32_t row = 0; row < box.height; row++) {
		if (y + row < 0 || y + row >= (int32_t) canvas->height)
			continue;
		const uint8_t *coverage = cached ? cached + row * box.width : drawn;
		if (!cached)
			truetype_row (style->outlines, &box, row, drawn);
		uint32_t *pixels = canvas->pixels + (y + row) * canvas->pitch;
		for (int32_t i = 0; i < box.width; i++)
			if (coverage[i] && x + i >= 0 && x + i < (int32_t) canvas->width)
				pixels[x + i] = blend (pixels[x + i], color, coverage[i]);
	}
}

static void draw_glyph (const Canvas *canvas, const Style *style, int32_t x, int32_t y, char c, uint32_t color)
{
	if (c < 0x20 || c > 0x7e)
		c = '?';
	if (style->outlines) {
		draw_outline (canvas, style, x, y, c, color);
		return;
	}
	const uint8_t *glyph = style->font->glyphs[c - 0x20];
	for (uint32_t row = 0; row < GLYPH_HEIGHT; row++) {
		for (uint32_t column = 0; column < GLYPH_WIDTH; column++)
			if (glyph[row] & (0x80 >> column))
				fill_rect (canvas, x + column * style->scale, y + row * style->scale,
					   x + (column + 1) * style->scale, y + (row + 1) * style->scale, color);
	}
}

static uint32_t string_length (const char *text)
{
	uint32_t n = 0;
	while (text[n])
		n++;
	return n;
}

static int same_text (const char *a, const char *b)
{
	while (*a && *a == *b) {
		a++;
		b++;
	}
	return *a == *b;
}

static void copy_bytes (void *to, const void *from, uint32_t length)
{
	for (uint32_t i = 0; i < length; i++)
		((uint8_t *) to)[i] = ((const uint8_t *) from)[i];
}

/* A line of text being put together */
#define LINE_CAPACITY 256

typedef struct {
	char data[LINE_CAPACITY];
	uint32_t length;
} Line;

static void line_clear (Line *line)
{
	line->length = 0;
	line->data[0] = 0;
}

static void line_add_char (Line *line, char c)
{
	if (line->length + 1 < LINE_CAPACITY) {
		line->data[line->length++] = c;
		line->data[line->length] = 0;
	}
}

static void line_add (Line *line, const char *text)
{
	for (; *text; text++)
		line_add_char (line, *text);
}

/* Adds text, or its start and "..." when it is wider than room pixels */
static void line_add_fitted (Line *line, const Style *style, const char *text, uint32_t room)
{
	if (text_width (style, text) <= room) {
		line_add (line, text);
		return;
	}
	uint32_t used = text_width (style, "...");
	if (used > room)
		return;
	while (*text && (used += letter_width (style, *text)) <= room)
		line_add_char (line, *text++);
	line_add (line, "...");
}

/* Lowercase, with at least min_digits digits */
static void line_add_hex (Line *line, uint32_t value, uint32_t min_digits)
{
	int started = 0;
	for (int digit = 7; digit >= 0; digit--) {
		uint32_t nibble = (value >> (4 * digit)) & 0xf;
		if (nibble || (uint32_t) digit < min_digits)
			started = 1;
		if (started)
			line_add_char (line, "0123456789abcdef"[nibble]);
	}
}

static void line_add_address (Line *line, uint32_t value)
{
	line_add (line, "0x");
	line_add_hex (line, value, 8);
}

static void line_add_decimal (Line *line, uint32_t value)
{
	char digits[10];
	int count = 0;
	do {
		uint32_t next = divide (value, 10);
		digits[count++] = '0' + (value - next * 10);
		value = next;
	} while (value);
	while (count)
		line_add_char (line, digits[--count]);
}

static void draw_string (const Canvas *canvas, const Style *style, int32_t x, int32_t y, const char *text,
			 uint32_t color)
{
	for (; *text; x += letter_width (style, *text++))
		draw_glyph (canvas, style, x, y, *text, color);
}

/* Eight digits of the same width, to compare values above each other */
static void draw_value (const Canvas *canvas, const Style *style, int32_t x, int32_t y, uint32_t value)
{
	Line digits;
	line_clear (&digits);
	line_add_hex (&digits, value, 8);
	uint32_t width = digit_width (style);
	for (uint32_t i = 0; i < digits.length; i++) {
		int32_t spare = width - letter_width (style, digits.data[i]);
		draw_glyph (canvas, style, x + i * width + (spare > 0 ? spare >> 1 : 0), y, digits.data[i], TEXT);
	}
}

/* One line, shortened with "..." when it does not fit */
static void draw_text (const Canvas *canvas, const Style *style, int32_t x, int32_t y, int32_t right,
		       const char *text, uint32_t color)
{
	Line fitted;
	line_clear (&fitted);
	line_add_fitted (&fitted, style, text, right > x ? right - x : 0);
	draw_string (canvas, style, x, y, fitted.data, color);
}

typedef struct {
	const Canvas *canvas;
	Style title, body;
	int32_t margin, gap;
} Layout;

/* Draws a column's heading, returns the y of the first line below it */
static int32_t draw_heading (const Layout *layout, Box box, const char *heading)
{
	draw_text (layout->canvas, &layout->body, box.x0, box.y0, box.x1, heading, MUTED);
	return box.y0 + line_height (&layout->body) + layout->gap / 2;
}

static uint32_t rows_below (const Layout *layout, Box box, int32_t first)
{
	int32_t room = box.y1 - first;
	return room > 0 ? divide (room, line_height (&layout->body)) : 0;
}

/* "<function> +0x84" within room pixels, the function shortened first */
static void frame_label (Line *label, const Style *style, const Frame *frame, uint32_t room)
{
	Line offset;
	line_clear (&offset);
	if (frame->has_offset) {
		line_add (&offset, " +0x");
		line_add_hex (&offset, frame->offset, 1);
	}
	uint32_t reserved = text_width (style, offset.data);
	line_add_fitted (label, style, frame->function, room > reserved ? room - reserved : 0);
	line_add (label, offset.data);
}

#define REGISTER_ROWS 16
/* Between the two columns of registers, in digits */
#define REGISTER_GAP 3

/* From a register's name to its value */
static uint32_t register_name_width (const Style *style)
{
	return text_width (style, "r00") + digit_width (style);
}

static uint32_t register_width (const Style *style)
{
	return register_name_width (style) + 8 * digit_width (style);
}

static const char special_names[SPECIAL_REGISTERS][4] = { "pc", "lr", "ctr", "cr", "msr" };
#define SPECIAL_ROWS 3

static void draw_register (const Layout *layout, int32_t x, int32_t y, const char *name, uint32_t value)
{
	draw_string (layout->canvas, &layout->body, x, y, name, MUTED);
	draw_value (layout->canvas, &layout->body, x + register_name_width (&layout->body), y, value);
}

static void draw_registers (const Layout *layout, Box box, const CrashReport *report)
{
	const Style *body = &layout->body;
	int32_t top = draw_heading (layout, box, "Registers");
	uint32_t second = register_width (body) + REGISTER_GAP * digit_width (body);
	for (uint32_t n = 0; n < SPECIAL_REGISTERS; n++)
		draw_register (layout, box.x0 + (n < SPECIAL_ROWS ? 0 : second), top + (n % SPECIAL_ROWS) * line_height (body),
			       special_names[n], report->special[n]);
	top += SPECIAL_ROWS * line_height (body) + layout->gap / 2;
	for (uint32_t n = 0; n < 2 * REGISTER_ROWS; n++) {
		Line name;
		line_clear (&name);
		line_add (&name, "r");
		line_add_decimal (&name, n);
		draw_register (layout, box.x0 + (n < REGISTER_ROWS ? 0 : second), top + (n % REGISTER_ROWS) * line_height (body),
			       name.data, report->registers[n]);
	}
}

/* More than any text is wide */
#define ANY_WIDTH 0x10000

/* The module column starts after the longest function, so that the eye does not travel across the panel */
typedef struct {
	uint32_t label, module;
} FrameColumns;

static FrameColumns measure_frames (const Style *style, const CrashReport *report, uint32_t shown, uint32_t room)
{
	FrameColumns widths = { 0, 0 };
	uint32_t module_limit = (room * 3) >> 3;
	for (uint32_t i = 0; i < shown; i++) {
		Line label;
		line_clear (&label);
		frame_label (&label, style, &report->frames[i], ANY_WIDTH);
		uint32_t width = text_width (style, label.data), module = text_width (style, report->frames[i].module);
		if (width > widths.label)
			widths.label = width;
		if (module > widths.module)
			widths.module = module < module_limit ? module : module_limit;
	}
	uint32_t reserved = widths.module + 2 * digit_width (style);
	uint32_t left = room > reserved ? room - reserved : 0;
	if (widths.label > left)
		widths.label = left;
	return widths;
}

static void draw_frame_row (const Layout *layout, Box box, int32_t y, const Frame *frame, FrameColumns widths)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	Line label, module;
	line_clear (&label);
	line_clear (&module);
	frame_label (&label, body, frame, widths.label);
	line_add_fitted (&module, body, frame->module, widths.module);
	draw_string (canvas, body, box.x0, y, label.data, frame->system ? MUTED : TEXT);
	draw_string (canvas, body, box.x0 + widths.label + 2 * digit_width (body), y, module.data, MUTED);
}

static void draw_more (const Layout *layout, int32_t x, int32_t y, uint32_t count, const char *noun)
{
	Line line;
	line_clear (&line);
	line_add (&line, "+ ");
	line_add_decimal (&line, count);
	line_add (&line, noun);
	draw_string (layout->canvas, &layout->body, x, y, line.data, MUTED);
}

static int first_program_frame (const CrashReport *report)
{
	for (int i = 0; i < report->frame_count; i++)
		if (!report->frames[i].system)
			return i;
	return -1;
}

static void draw_stack (const Layout *layout, Box box, const CrashReport *report)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	int32_t y = draw_heading (layout, box, "Stack trace");
	if (!report->frame_total) {
		draw_text (canvas, body, box.x0, y, box.x1, "No stack trace", MUTED);
		return;
	}
	uint32_t rows = rows_below (layout, box, y), stored = report->frame_count;
	uint32_t shown = stored < rows ? stored : rows;
	if (shown < report->frame_total && shown >= rows && rows)
		shown = rows - 1;
	int highlighted = first_program_frame (report);
	/* The first program frame sits on a grey band. It reaches
	 * into the rows around it, so it goes down before any text. */
	if (highlighted >= 0 && (uint32_t) highlighted < shown) {
		int32_t top = y + highlighted * line_height (body), pad = S (4);
		fill_rect (canvas, box.x0 - layout->gap / 2, top - pad, box.x1, top + line_height (body) + pad, HIGHLIGHT);
	}
	FrameColumns widths = measure_frames (body, report, shown, box.x1 - box.x0);
	for (uint32_t i = 0; i < shown; i++)
		draw_frame_row (layout, box, y + i * line_height (body), &report->frames[i], widths);
	if (shown < report->frame_total && rows)
		draw_more (layout, box.x0, y + shown * line_height (body), report->frame_total - shown, " more");
}

static void draw_raw (const Layout *layout, Box box, const CrashReport *report)
{
	const Style *body = &layout->body;
	int32_t y = draw_heading (layout, box, "Log");
	uint32_t rows = rows_below (layout, box, y), hidden = 0;
	if (report->raw_count > (int) rows && rows) {
		hidden = report->raw_count - (rows - 1);
		draw_more (layout, box.x0, y, hidden, " earlier");
		y += line_height (body);
	}
	for (int i = hidden; i < report->raw_count; i++, y += line_height (body))
		draw_text (layout->canvas, body, box.x0, y, box.x1, report->raw[i], TEXT);
}

static const char *title_text (ReportKind kind)
{
	switch (kind) {
	case REPORT_MEMORY:
		return "Invalid memory access";
	case REPORT_ILLEGAL:
		return "Illegal instruction";
	case REPORT_ABORT:
		return "Abort";
	case REPORT_CRASHED:
		return "Exception";
	default:
		return "Fatal error";
	}
}

/* Four bytes of letters, digits or punctuation: a string used as a pointer */
static int looks_like_text (uint32_t value)
{
	for (int shift = 0; shift < 32; shift += 8) {
		uint32_t c = (value >> shift) & 0xff;
		if (c < 0x21 || c > 0x7e)
			return 0;
	}
	return 1;
}

#define NULL_POINTER_RANGE 0x10000

static void describe_memory_access (Line *line, uint32_t address)
{
	line_add (line, "Address ");
	line_add_address (line, address);
	if (address < NULL_POINTER_RANGE) {
		line_add (line, " (null");
		if (address) {
			line_add (line, " + 0x");
			line_add_hex (line, address, 1);
		}
		line_add (line, ")");
	} else if (looks_like_text (address)) {
		line_add (line, " (\"");
		for (int shift = 24; shift >= 0; shift -= 8)
			line_add_char (line, (address >> shift) & 0xff);
		line_add (line, "\")");
	}
}

/* What went wrong, and where. An abort is inside a system library: the first program frame, which the stack trace
 * marks, says more than its place. */
static void describe_detail (Line *line, const Style *style, const CrashReport *report, uint32_t room)
{
	line_clear (line);
	switch (report->kind) {
	case REPORT_MEMORY:
		describe_memory_access (line, report->address);
		break;
	case REPORT_ILLEGAL:
		line_add (line, "Address ");
		line_add_address (line, report->address);
		break;
	default:
		line_add (line, report->message);
	}
	if (report->has_crash && report->kind != REPORT_STOPPED && report->kind != REPORT_ABORT) {
		line_add (line, line->length ? " in " : "In ");
		uint32_t used = text_width (style, line->data);
		frame_label (line, style, &report->crash, room > used ? room - used : 0);
	}
}

static void line_add_fact (Line *line, const char *text)
{
	if (line->length)
		line_add (line, ", ");
	line_add (line, text);
}

/* Program, core and pid, uptime */
static void describe_facts (Line *line, const CrashReport *report)
{
	line_clear (line);
	if (report->program[0])
		line_add_fact (line, report->program);
	if (report->kind != REPORT_STOPPED) {
		line_add_fact (line, "core ");
		line_add_decimal (line, report->core);
		line_add (line, ", pid ");
		line_add_decimal (line, report->process);
	}
	if (report->uptime[0]) {
		line_add_fact (line, "uptime ");
		line_add (line, report->uptime);
	}
}

static Layout make_layout (const Canvas *canvas, const Font *font, TrueType *outlines)
{
	uint32_t scale = canvas->height >= 1000 ? 2 : 1;
	Layout layout = { canvas, { font, 2 * scale, 0, 0, 0 }, { font, scale, 0, 0, 0 }, S (60), S (24) };
	if (outlines) {
		/* No smaller than on the GamePad, where 32 rows of 1080 would be hard to read */
		uint32_t line = S (32) > 16 ? S (32) : 16;
		line = line < TRUETYPE_MOST_SIZE / 2 ? line : TRUETYPE_MOST_SIZE / 2;
		layout.body.line = line;
		layout.body.size = (line * 7) >> 3;
		layout.title.line = 2 * line;
		layout.title.size = (line * 7) >> 2;
		layout.body.outlines = layout.title.outlines = outlines;
	}
	return layout;
}

/* Draws what surrounds the columns: the title and the detail, and the line at the bottom with the facts and what
 * the buttons do. Returns the room between them. */
static Box draw_frame (const Layout *layout, const char *title, const char *detail, const char *facts,
		       const char *buttons)
{
	const Canvas *canvas = layout->canvas;
	const Style *large = &layout->title, *body = &layout->body;
	int32_t left = layout->margin, right = canvas->width - left, height = canvas->height;
	int32_t detail_y = S (36) + line_height (large) + S (4), top = detail_y + line_height (body) + S (24);
	int32_t footer_y = height - S (28) - line_height (body), bottom = footer_y - S (20);
	int32_t buttons_x = right - text_width (body, buttons);

	fill_rect (canvas, 0, 0, canvas->width, height, BACKGROUND);
	fill_rect (canvas, left, top, right, top + 1, RULE);
	fill_rect (canvas, left, bottom, right, bottom + 1, RULE);
	draw_text (canvas, large, left, S (36), right, title, TEXT);
	draw_text (canvas, body, left, detail_y, right, detail, TEXT);
	draw_text (canvas, body, left, footer_y, buttons_x - 2 * digit_width (body), facts, MUTED);
	draw_string (canvas, body, buttons_x, footer_y, buttons, TEXT);
	return (Box) { left, top + S (24), right, bottom - S (16) };
}

/* Takes a column of the given width, and the line beside it, off the right of the room */
static Box split_right (const Layout *layout, Box *room, uint32_t width)
{
	Box column = *room;
	column.x0 = room->x1 - width;
	int32_t rule = column.x0 - layout->gap;
	fill_rect (layout->canvas, rule, room->y0, rule + 1, room->y1, RULE);
	room->x1 = rule - layout->gap;
	return column;
}

#define BUTTONS "POWER: turn off   EJECT: restart"

void draw_crash_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const CrashReport *report)
{
	Layout layout = make_layout (canvas, font, outlines);
	const Style *body = &layout.body;
	Line detail, facts;
	describe_detail (&detail, body, report, canvas->width - 2 * layout.margin);
	describe_facts (&facts, report);
	Box room = draw_frame (&layout, title_text (report->kind), detail.data, facts.data, BUTTONS);
	if (report->kind == REPORT_STOPPED) {
		draw_raw (&layout, room, report);
		return;
	}
	if (report->has_registers)
		draw_registers (&layout, split_right (&layout, &room, 2 * register_width (body) + REGISTER_GAP * digit_width (body)), report);
	draw_stack (&layout, room, report);
}

/* The screen for a fault or panic in IOSU */

static const char *process_name (uint32_t process)
{
	static const char *const names[] = { "IOS-KERNEL", "IOS-MCP", "IOS-BSP", "IOS-CRYPTO", "IOS-USB",
					     "IOS-FS", "IOS-PAD", "IOS-NET", "IOS-ACP", "IOS-NSEC",
					     "IOS-AUXIL", "IOS-NIM-BOSS", "IOS-FPD", "IOS-TEST" };
	return process < sizeof names / sizeof names[0] ? names[process] : "Unknown process";
}

/* "IOS-FS thread 42 stopped", and an illegal instruction's address */
static void describe_fault (Line *line, const FaultReport *report)
{
	line_add (line, process_name (report->process));
	line_add (line, " thread ");
	line_add_decimal (line, report->thread);
	line_add (line, report->panicked ? " panicked" : " stopped");
	if (report->in_kernel)
		line_add (line, " in the kernel");
	if (report->illegal) {
		line_add (line, ": illegal instruction at ");
		line_add_address (line, report->instruction);
	}
}

static void describe_fault_facts (Line *line, const FaultReport *report)
{
	line_add (line, "pid ");
	line_add_decimal (line, report->process);
	if (report->agent_thread)
		line_add_fact (line, report->agent_thread);
	if (report->stopped > 1) {
		line_add (line, ", other stopped threads: ");
		line_add_decimal (line, report->stopped - 1);
	}
}

static const char fault_registers[FAULT_REGISTERS][4] = { "pc", "lr", "sp", "r0", "r1", "r2", "r3", "r4",
							  "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12" };

static void draw_fault_registers (const Layout *layout, Box box, const FaultReport *report)
{
	const Style *body = &layout->body;
	int32_t x = box.x0, y = draw_heading (layout, box, "Registers");
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++, y += line_height (body))
		draw_register (layout, x, y, fault_registers[i], report->registers[i]);
}

/* Text over as many lines as it needs, returns the y below them */
static int32_t draw_wrapped (const Layout *layout, int32_t x, int32_t y, int32_t right, const char *text, uint32_t color)
{
	const Style *body = &layout->body;
	while (*text) {
		Line line;
		line_clear (&line);
		int32_t end = x;
		do {
			end += letter_width (body, *text);
			line_add_char (&line, *text++);
		} while (*text && end + (int32_t) letter_width (body, *text) <= right);
		draw_string (layout->canvas, body, x, y, line.data, color);
		y += line_height (body);
	}
	return y;
}

/* What the registers do not say, in lines of at most 80 characters to fit the GamePad */
static void draw_fault_notes (const Layout *layout, Box box, const FaultReport *report)
{
	const char *const notes[] = {
		report->panicked  ? "The thread called IOS_Panic, which a process does on purpose."
		: report->illegal ? "pc is just past the instruction."
				  : "IOSU did not record what kind of fault this was, or its address.",
		report->panicked  ? "The registers are from that call."
		: report->illegal ? ""
				  : "pc is past the instruction: 8 bytes after a bad data access, 4 after a bad jump.",
		report->in_kernel ? "It was in a system call, so the kernel's own data may be damaged now."
				  : "The running program was stopped. The rest of IOSU is still running.",
	};
	int32_t y = draw_heading (layout, box, "What happened");
	if (report->panicked) {
		const char *message = report->message[0] ? report->message : "No message";
		y = draw_wrapped (layout, box.x0, y, box.x1, message, TEXT) + layout->gap / 2;
	}
	for (uint32_t i = 0; i < sizeof notes / sizeof notes[0]; i++, y += line_height (&layout->body))
		draw_text (layout->canvas, &layout->body, box.x0, y, box.x1, notes[i], report->panicked ? MUTED : TEXT);
}

void draw_fault_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const FaultReport *report)
{
	Layout layout = make_layout (canvas, font, outlines);
	Line detail, facts;
	line_clear (&detail);
	line_clear (&facts);
	describe_fault (&detail, report);
	describe_fault_facts (&facts, report);
	Box room = draw_frame (&layout, report->panicked ? "IOSU panic" : "IOSU fault", detail.data, facts.data,
			       report->no_buttons ? "Hold POWER to turn off" : BUTTONS);
	draw_fault_registers (&layout, split_right (&layout, &room, register_width (&layout.body)), report);
	draw_fault_notes (&layout, room, report);
}

/* Adds the line to out and empties it, and returns out's new length */
static uint32_t flush_line (Line *line, char *out, uint32_t length)
{
	copy_bytes (out + length, line->data, line->length);
	length += line->length;
	line_clear (line);
	return length;
}

uint32_t write_fault_text (const FaultReport *report, char *out)
{
	uint32_t length = 0;
	Line line;
	line_clear (&line);
	/* The log before it may end inside a line */
	line_add (&line, report->panicked ? "\ncafe-debug: IOSU panic: " : "\ncafe-debug: IOSU fault: ");
	describe_fault (&line, report);
	line_add (&line, ", ");
	describe_fault_facts (&line, report);
	if (report->panicked) {
		length = flush_line (&line, out, length);
		line_add (&line, "\ncafe-debug: message: ");
		line_add (&line, report->message);
		length = flush_line (&line, out, length);
	}
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++) {
		if (i & 3)
			line_add_char (&line, ' ');
		else
			line_add (&line, "\ncafe-debug: ");
		line_add (&line, fault_registers[i]);
		line_add_char (&line, ' ');
		line_add_hex (&line, report->registers[i], 8);
		if ((i & 3) == 3)
			length = flush_line (&line, out, length);
	}
	out[length++] = '\n';
	return length;
}

/* Parsing the kernel's report */

static int starts_with (const char *text, uint32_t length, const char *prefix)
{
	uint32_t i = 0;
	for (; prefix[i]; i++)
		if (i >= length || text[i] != prefix[i])
			return 0;
	return 1;
}

static int32_t find_last (const char *text, uint32_t length, const char *needle, uint32_t before)
{
	int32_t n = string_length (needle);
	for (int32_t i = (int32_t) before - n; i >= 0; i--)
		if (starts_with (text + i, length - i, needle))
			return i;
	return -1;
}

/* The index just after the first occurrence of needle, or -1 */
static int32_t find_after (const char *text, uint32_t length, const char *needle)
{
	uint32_t n = string_length (needle);
	for (uint32_t i = 0; i + n <= length; i++)
		if (starts_with (text + i, length - i, needle))
			return i + n;
	return -1;
}

static int is_digit (char c)
{
	return c >= '0' && c <= '9';
}

#define UPTIME_CHARS 13

static int has_uptime (const char *line, uint32_t length)
{
	if (length < UPTIME_CHARS || line[12] != ':')
		return 0;
	for (uint32_t i = 0; i < 12; i++) {
		if (i == 2 || i == 5 || i == 8) {
			if (line[i] != ';' && line[i] != ':')
				return 0;
		} else if (!is_digit (line[i]))
			return 0;
	}
	return 1;
}

/* Skips the "00;00;55;914: " uptime that starts most syslog lines */
static void strip_uptime (const char **line, uint32_t *length)
{
	if (has_uptime (*line, *length)) {
		uint32_t skip = UPTIME_CHARS;
		if (*length > skip && (*line)[skip] == ' ')
			skip++;
		*line += skip;
		*length -= skip;
	}
}

/* Printable characters only, without ANSI escape sequences; text that does not fit ends in "..." */
static void copy (char *out, uint32_t capacity, const char *text, uint32_t length)
{
	uint32_t i = 0, j = 0;
	for (; j < length && i + 1 < capacity; j++) {
		if (text[j] == 0x1b && j + 1 < length && text[j + 1] == '[') {
			for (j += 2; j < length && (text[j] < 0x40 || text[j] > 0x7e); j++)
				;
			continue;
		}
		out[i++] = text[j] >= 0x20 && text[j] <= 0x7e ? text[j] : '?';
	}
	out[i] = 0;
	if (j < length && capacity > 4)
		for (uint32_t dot = 1; dot <= 3; dot++)
			out[i - dot] = '.';
}

static uint32_t hex_digit (char c)
{
	if (is_digit (c))
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return 16;
}

static uint32_t parse_hex (const char *text, uint32_t length, uint32_t *i)
{
	uint32_t value = 0;
	for (; *i < length; (*i)++) {
		uint32_t digit = hex_digit (text[*i]);
		if (digit == 16)
			break;
		value = value << 4 | digit;
	}
	return value;
}

static uint32_t parse_decimal (const char *text, uint32_t length, uint32_t *i)
{
	uint32_t value = 0;
	for (; *i < length && is_digit (text[*i]); (*i)++)
		value = value * 10 + text[*i] - '0';
	return value;
}

static int ends_with (const char *text, const char *suffix)
{
	uint32_t n = string_length (text), s = string_length (suffix);
	return n >= s && same_text (text + n - s, suffix);
}

/* "safe|main+0x198", "coreinit.rpl|$TEXT+0x170" or "<unknown>+0x0" */
static void parse_frame (const char *location, uint32_t length, uint32_t address, Frame *frame)
{
	int32_t bar = -1, plus = -1;
	for (uint32_t i = 0; i < length; i++) {
		if (location[i] == '|' && bar < 0)
			bar = i;
		if (location[i] == '+' && starts_with (location + i + 1, length - i - 1, "0x"))
			plus = i;
	}
	uint32_t module_end = bar >= 0 ? (uint32_t) bar : (plus >= 0 ? (uint32_t) plus : length);
	uint32_t function_end = plus >= 0 ? (uint32_t) plus : length;
	frame->address = address;
	frame->has_offset = 0;
	frame->offset = 0;
	copy (frame->module, sizeof frame->module, location, module_end);

	char name[NAME_LENGTH];
	name[0] = 0;
	if (bar >= 0)
		copy (name, sizeof name, location + bar + 1, function_end - bar - 1);
	if (name[0]) {
		demangle (name, frame->function, sizeof frame->function);
		if (plus >= 0) {
			uint32_t i = plus + 3;
			frame->offset = parse_hex (location, length, &i);
			frame->has_offset = 1;
		}
	} else {
		Line unnamed;
		line_clear (&unnamed);
		line_add_address (&unnamed, address);
		copy (frame->function, sizeof frame->function, unnamed.data, unnamed.length);
	}
	frame->system = !frame->module[0] || same_text (frame->module, "<unknown>") || ends_with (frame->module, ".rpl");
}

static void add_frame (CrashReport *report, const Frame *frame)
{
	if (report->frame_count < FRAME_COUNT)
		copy_bytes (&report->frames[report->frame_count++], frame, sizeof *frame);
	report->frame_total++;
}

/* "0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198": the third field on */
static void parse_stack_line (const char *line, uint32_t length, CrashReport *report, int first)
{
	uint32_t i = 0;
	for (int field = 0; field < 2; field++) {
		while (i < length && line[i] != ' ')
			i++;
		while (i < length && line[i] == ' ')
			i++;
	}
	if (!starts_with (line + i, length - i, "0x"))
		return;
	i += 2;
	uint32_t address = parse_hex (line, length, &i);
	while (i < length && line[i] == ' ')
		i++;
	if (!address)
		return;
	Frame frame;
	parse_frame (line + i, length - i, address, &frame);
	if (first && report->has_crash && same_text (frame.module, report->crash.module)
	    && same_text (frame.function, report->crash.function))
		return;
	add_frame (report, &frame);
}

static void parse_registers (const char *line, uint32_t length, CrashReport *report)
{
	for (uint32_t i = 0; i + 1 < length; i++) {
		if (line[i] != 'r' || !is_digit (line[i + 1]) || (i && line[i - 1] != ' '))
			continue;
		i++;
		uint32_t n = parse_decimal (line, length, &i);
		while (i < length && (line[i] == ' ' || line[i] == '='))
			i++;
		if (i + 2 < length && line[i] == '0' && line[i + 1] == 'x' && n < 32) {
			i += 2;
			report->registers[n] = parse_hex (line, length, &i);
			report->has_registers = 1;
		}
	}
}

/* "CTR   = 0x01150CB8" */
static void parse_special (const char *line, uint32_t length, CrashReport *report)
{
	static const char names[SPECIAL_REGISTERS][6] = { "SRR0 ", "LR ", "CTR ", "CR ", "SRR1 " };
	for (uint32_t n = 0; n < SPECIAL_REGISTERS; n++) {
		int32_t at = starts_with (line, length, names[n]) ? find_after (line, length, "= 0x") : -1;
		if (at >= 0) {
			uint32_t i = at;
			report->special[n] = parse_hex (line, length, &i);
		}
	}
}

/* "SRR0  = 0x0C000C18 safe|run_core2+0x6C" */
static void parse_crash_site (const char *line, uint32_t length, CrashReport *report)
{
	uint32_t i = 4;
	while (i < length && (line[i] == ' ' || line[i] == '='))
		i++;
	if (!starts_with (line + i, length - i, "0x"))
		return;
	i += 2;
	uint32_t address = parse_hex (line, length, &i);
	while (i < length && line[i] == ' ')
		i++;
	parse_frame (line + i, length - i, address, &report->crash);
	report->has_crash = 1;
	add_frame (report, &report->crash);
}

/* "--Proc15-Core2--------- OSContext 0x10507DA0 ----" */
static void parse_thread (const char *line, uint32_t length, CrashReport *report)
{
	uint32_t i = 6;
	report->process = parse_decimal (line, length, &i);
	if (starts_with (line + i, length - i, "-Core")) {
		i += 5;
		report->core = parse_decimal (line, length, &i);
	}
}

typedef struct {
	const char *text;
	uint32_t length, position;
} Lines;

static int next_line (Lines *lines, const char **line, uint32_t *length)
{
	while (lines->position < lines->length
	       && (lines->text[lines->position] == '\n' || lines->text[lines->position] == '\r'))
		lines->position++;
	if (lines->position >= lines->length)
		return 0;
	uint32_t start = lines->position;
	while (lines->position < lines->length && lines->text[lines->position] != '\n'
	       && lines->text[lines->position] != '\r')
		lines->position++;
	*line = lines->text + start;
	*length = lines->position - start;
	strip_uptime (line, length);
	return 1;
}

/* A new uptime can start an entry without a line break after the last one. */
static uint32_t line_start (const char *text, uint32_t end)
{
	uint32_t start = end;
	while (start > 0 && text[start - 1] != '\n' && text[start - 1] != '\r') {
		start--;
		if (has_uptime (text + start, end - start))
			break;
	}
	return start;
}

/* The last non-empty line that ends before position */
static int line_before (const char *text, uint32_t position, const char **line, uint32_t *length)
{
	uint32_t end = position;
	while (end > 0) {
		while (end > 0 && (text[end - 1] == '\n' || text[end - 1] == '\r'))
			end--;
		uint32_t start = line_start (text, end);
		const char *l = text + start;
		uint32_t n = end - start;
		strip_uptime (&l, &n);
		while (n && l[n - 1] == ' ')
			n--;
		if (n) {
			*line = l;
			*length = n;
			return 1;
		}
		end = start;
	}
	return 0;
}

/* Milliseconds since boot of the uptime prefix on or nearest above the given text, or -1. */
static int32_t uptime_millis (const char *text, uint32_t position)
{
	uint32_t end = position;
	for (;;) {
		uint32_t start = line_start (text, end);
		const char *l = text + start;
		if (has_uptime (l, end - start)) {
			int32_t hours = (l[0] - '0') * 10 + l[1] - '0';
			int32_t minutes = (l[3] - '0') * 10 + l[4] - '0';
			int32_t seconds = (l[6] - '0') * 10 + l[7] - '0';
			int32_t millis = (l[9] - '0') * 100 + (l[10] - '0') * 10 + l[11] - '0';
			return ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis;
		}
		if (!start)
			return -1;
		end = start - 1;
	}
}

static uint32_t append (char *out, uint32_t used, const char *text, uint32_t length)
{
	for (uint32_t i = 0; i < length && used + 1 < LINE_LENGTH; i++)
		out[used++] = text[i];
	return used;
}

/* "OSPanic in "D:/.../seadAssertCafe.cpp" at line 23 on thread ..." as "OSPanic in seadAssertCafe.cpp at line 23" */
static void panic_place (const char *line, uint32_t length, CrashReport *report)
{
	int32_t path = find_after (line, length, "OSPanic in \"");
	uint32_t quote = path < 0 ? length : (uint32_t) path;
	while (quote < length && line[quote] != '"')
		quote++;
	if (quote >= length) {
		copy (report->message, sizeof report->message, line, length);
		return;
	}
	uint32_t file = path;
	for (uint32_t i = path; i < quote; i++)
		if (line[i] == '/' || line[i] == '\\')
			file = i + 1;
	char place[LINE_LENGTH];
	uint32_t used = append (place, 0, "OSPanic in ", 11);
	used = append (place, used, line + file, quote - file);
	int32_t number = find_after (line + quote, length - quote, " at line ");
	if (number >= 0) {
		uint32_t start = quote + number, end = start;
		parse_decimal (line, length, &end);
		used = append (place, used, " at line ", 9);
		used = append (place, used, line + start, end - start);
	}
	copy (report->message, sizeof report->message, place, used);
}

static int is_cause (const char *line, uint32_t length)
{
	if (starts_with (line, length, "OSPanic"))
		return 1;
	if (!starts_with (line, length, "Core") || length < 6 || !is_digit (line[4]))
		return 0;
	uint32_t i = 4;
	while (i < length && is_digit (line[i]))
		i++;
	return i < length && line[i] == ':';
}

static int is_noise (const char *line, uint32_t n)
{
	return starts_with (line, n, "KiCbl") || starts_with (line, n, "Pending") || starts_with (line, n, "INFO");
}

static int panic_message (const char *text, const char *line, uint32_t n, const char *panic)
{
	if (is_noise (line, n) || is_cause (line, n) || starts_with (line, n, "--Proc")
	    || starts_with (line, n, "ProcUI:") || starts_with (line, n, "MCP:") || starts_with (line, n, "FSA:")
	    || starts_with (line, n, "FS:") || starts_with (line, n, "IM:") || starts_with (line, n, "AppPanic "))
		return 0;
	int32_t before = uptime_millis (text, line - text);
	int32_t now = uptime_millis (text, panic - text);
	return before < 0 || now < 0 || (now - before <= 1000 && before - now <= 1000);
}

/* The kernel's line above the context: what kind of crash it is */
static void parse_cause (const char *text, const char *line, uint32_t length, CrashReport *report)
{
	report->kind = REPORT_CRASHED;
	copy (report->message, sizeof report->message, line, length);
	int32_t at = find_after (line, length, "invalid access of 0x");
	if (at >= 0) {
		uint32_t i = at;
		report->kind = REPORT_MEMORY;
		report->address = parse_hex (line, length, &i);
		return;
	}
	at = find_after (line, length, "Illegal instruction/operation at or around 0x");
	if (at >= 0) {
		uint32_t i = at;
		report->kind = REPORT_ILLEGAL;
		report->address = parse_hex (line, length, &i);
		return;
	}
	if (starts_with (line, length, "OSPanic")) {
		const char *previous;
		uint32_t previous_length;
		report->kind = REPORT_ABORT;
		if (line_before (text, line - text, &previous, &previous_length)
		    && panic_message (text, previous, previous_length, line)) {
			copy (report->message, sizeof report->message, previous, previous_length);
			return;
		}
		panic_place (line, length, report);
	}
}

static void parse_context (const char *text, uint32_t context, uint32_t end, CrashReport *report)
{
	const char *line;
	uint32_t n;
	if (line_before (text, context, &line, &n)) {
		const char *candidate = line;
		uint32_t candidate_length = n;
		/* The kernel can insert diagnostic banners between the cause and context. */
		for (uint32_t checked = 0; checked < 16; checked++) {
			if (starts_with (candidate, candidate_length, "--Proc")
			    || find_after (candidate, candidate_length, "COS encountered unrecoverable") >= 0)
				break;
			if (is_cause (candidate, candidate_length)) {
				line = candidate;
				n = candidate_length;
				break;
			}
			if (!line_before (text, candidate - text, &candidate, &candidate_length))
				break;
		}
		parse_cause (text, line, n, report);
	} else
		report->kind = REPORT_CRASHED;

	Lines lines = { text, end, context };
	int in_stack = 0, stack_frames = 0;
	while (next_line (&lines, &line, &n)) {
		parse_special (line, n, report);
		if (starts_with (line, n, "--Proc")) {
			parse_thread (line, n, report);
		} else if (starts_with (line, n, "SRR0")) {
			parse_crash_site (line, n, report);
		} else if (line[0] == 'r' && n > 1 && is_digit (line[1])) {
			parse_registers (line, n, report);
		} else if (starts_with (line, n, "Address:")) {
			in_stack = 1;
		} else if (in_stack && starts_with (line, n, "0x")) {
			parse_stack_line (line, n, report, !stack_frames++);
		} else if (in_stack && !starts_with (line, n, "INFO")) {
			break;
		}
	}
}

static void parse_raw (const char *text, uint32_t end, CrashReport *report)
{
	uint32_t position = end;
	const char *line;
	uint32_t n;
	int count = 0;
	char lines[RAW_LINES][LINE_LENGTH];
	while (count < RAW_LINES && line_before (text, position, &line, &n)) {
		position = line - text;
		if (is_noise (line, n))
			continue;
		copy (lines[count++], LINE_LENGTH, line, n);
	}
	for (int i = 0; i < count; i++)
		copy (report->raw[i], LINE_LENGTH, lines[count - 1 - i], string_length (lines[count - 1 - i]));
	report->raw_count = count;
}

static const char crash_marker[] = "COS encountered unrecoverable";

/* The start of the last line that is MCP's marker with an uptime in front, or -1 */
static int32_t find_marker_line (const char *text, uint32_t length)
{
	uint32_t before = length;
	for (;;) {
		int32_t at = find_last (text, length, crash_marker, before);
		if (at < 0)
			return -1;
		uint32_t start = line_start (text, at);
		if (has_uptime (text + start, length - start))
			return start;
		before = at + sizeof crash_marker - 2;
	}
}

/* "00:01:03:314: ..." gives "00:01:03" */
static void parse_uptime (const char *line, CrashReport *report)
{
	copy (report->uptime, sizeof report->uptime, line, 8);
	for (int i = 0; i < 8; i++)
		if (report->uptime[i] == ';')
			report->uptime[i] = ':';
}

/* The program that crashed: SRR0's module, or the first module of the stack that is not a system library */
static void name_program (CrashReport *report)
{
	const char *module = "";
	if (report->has_crash && !report->crash.system)
		module = report->crash.module;
	else
		for (int i = 0; i < report->frame_count && !module[0]; i++)
			if (!report->frames[i].system)
				module = report->frames[i].module;
	if (same_text (module, "safe"))
		module = "safe.rpx";
	else if (same_text (module, "hbm"))
		module = "Home Menu";
	copy (report->program, sizeof report->program, module, string_length (module));
}

void parse_report (const char *text, uint32_t length, CrashReport *report)
{
	uint8_t *bytes = (uint8_t *) report;
	for (uint32_t i = 0; i < sizeof *report; i++)
		bytes[i] = 0;

	int32_t marker = find_marker_line (text, length);
	uint32_t end = marker >= 0 ? (uint32_t) marker : length;
	if (marker >= 0)
		parse_uptime (text + marker, report);
	int32_t context = find_last (text, length, "--Proc", end);
	if (context >= 0) {
		parse_context (text, context, end, report);
		name_program (report);
	} else {
		parse_raw (text, end, report);
	}
}

/* Raw boot log, newest line at the bottom. */

/* Minute uses zero for black. A full alpha byte can appear as red during boot. */
#define LOG_BACKGROUND 0u
#define LOG_TEXT RGB (0xc9, 0xd1, 0xd4)
#define LOG_TIME RGB (0x7c, 0x96, 0xa8)
#define LOG_SOURCE RGB (0x72, 0xd8, 0xd2)
#define LOG_MAX_LINES 128

/* A syslog line ends at a line break, or where another entry's uptime starts without one */
static int next_log_line (Lines *lines, const char **line, uint32_t *length)
{
	while (lines->position < lines->length
	       && (lines->text[lines->position] == '\n' || lines->text[lines->position] == '\r'))
		lines->position++;
	if (lines->position >= lines->length)
		return 0;
	uint32_t start = lines->position++;
	while (lines->position < lines->length && lines->text[lines->position] != '\n'
	       && lines->text[lines->position] != '\r'
	       && !(has_uptime (lines->text + lines->position, lines->length - lines->position)
		    && !is_digit (lines->text[lines->position - 1])))
		lines->position++;
	*line = lines->text + start;
	*length = lines->position - start;
	return 1;
}

/* The screen's text rows, top to bottom: which kept line each shows, and which of its wrapped parts */
#define LOG_MAX_ROWS 68
#define NO_LINE 0xffff

typedef struct {
	uint16_t line, part;
} LogRow;

/* Keep the ring's punctuation, including both "MCP:" and "[MCP]" source tags. */
static uint32_t log_source_end (const char *line, uint32_t length, uint32_t start)
{
	int bracket = start < length && line[start] == '[';
	uint32_t name = start + bracket;
	for (uint32_t i = name; i < length && i - name <= 24; i++) {
		char c = line[i];
		if (i > name && c == (bracket ? ']' : ':'))
			return i + 1;
		if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || is_digit (c) || c == '-' || c == '_'))
			break;
	}
	return start;
}

static void draw_log_scanline (const Canvas *canvas, const Style *style, uint32_t *pixels, uint32_t left,
			       const char *text, uint32_t first, uint32_t count, uint32_t time,
			       uint32_t source_end, uint32_t glyph_row)
{
	uint32_t x = 0;
	for (; x < left && x < canvas->width; x++)
		pixels[x] = LOG_BACKGROUND;
	for (uint32_t i = first; i < first + count; i++) {
		uint32_t bits = style->font->glyphs[(text[i] >= 0x20 && text[i] <= 0x7e ? text[i] : '?') - 0x20][glyph_row];
		uint32_t color = i < source_end ? LOG_SOURCE : LOG_TEXT;
		if (i < time)
			color = LOG_TIME;
		for (uint32_t column = 0; column < GLYPH_WIDTH; column++)
			for (uint32_t k = 0; k < style->scale && x < canvas->width; k++, x++)
				pixels[x] = bits & (0x80 >> column) ? color : LOG_BACKGROUND;
	}
	for (; x < canvas->width; x++)
		pixels[x] = LOG_BACKGROUND;
}

/* Start at the newest messages. The PowerPC may need the screen before the whole frame is drawn. */
int draw_log_screen (const Canvas *canvas, const Font *font, const char *text, uint32_t length, LogSink sink)
{
	Style style = { font, canvas->height >= 1000 ? 2 : 1, 0, 0, 0 };
	int32_t margin = S (60);
	int32_t room = canvas->width - 2 * margin;
	uint32_t columns = room > 0 ? divide (room, digit_width (&style)) : 0;
	uint32_t height = line_height (&style) + 4 * style.scale;
	uint32_t rows = canvas->height > 2 * (uint32_t) margin ? divide (canvas->height - 2 * margin, height) : 0;
	if (rows > LOG_MAX_ROWS)
		rows = LOG_MAX_ROWS;

	Lines lines = { text, length, 0 };
	static const char *starts[LOG_MAX_LINES];
	static uint32_t lengths[LOG_MAX_LINES];
	uint32_t count = 0;
	const char *line;
	uint32_t n;
	while (next_log_line (&lines, &line, &n)) {
		starts[count % LOG_MAX_LINES] = line;
		lengths[count % LOG_MAX_LINES] = n;
		count++;
	}

	/* Newest line at the bottom, each wrapped into as many rows as it needs */
	static LogRow slots[LOG_MAX_ROWS];
	/* One unterminated entry can span the whole snapshot. Keep it off the MCP worker stack. */
	static char clean[REPORT_TEXT + 1];
	uint32_t kept = count < LOG_MAX_LINES ? count : LOG_MAX_LINES;
	uint32_t free_rows = columns ? rows : 0;
	for (uint32_t i = 0; i < rows; i++)
		slots[i].line = NO_LINE;
	for (uint32_t i = 0; i < kept && free_rows; i++) {
		uint32_t index = (count - 1 - i) % LOG_MAX_LINES;
		copy (clean, sizeof clean, starts[index], lengths[index]);
		uint32_t total = string_length (clean);
		uint32_t parts = total ? divide (total + columns - 1, columns) : 1;
		for (uint32_t part = parts; part-- > 0 && free_rows;) {
			free_rows--;
			slots[free_rows] = (LogRow) { index, part };
		}
	}

	/* The rows sit at the bottom margin; the space above them is background */
	int32_t top = canvas->height - margin - rows * height;
	uint32_t cleaned = NO_LINE, total = 0, time = 0, source_end = 0;
	for (uint32_t y = canvas->height; y-- > 0;) {
		uint32_t *pixels = sink ? canvas->pixels : canvas->pixels + y * canvas->pitch;
		int32_t offset = (int32_t) y - top;
		uint32_t slot = offset >= 0 ? divide (offset, height) : rows;
		if (slot >= rows || slots[slot].line == NO_LINE || (uint32_t) offset - slot * height >= GLYPH_HEIGHT * style.scale) {
			for (uint32_t x = 0; x < canvas->width; x++)
				pixels[x] = LOG_BACKGROUND;
		} else {
			const LogRow *row = &slots[slot];
			if (row->line != cleaned) {
				copy (clean, sizeof clean, starts[row->line], lengths[row->line]);
				total = string_length (clean);
				time = has_uptime (clean, total) ? UPTIME_CHARS : 0;
				if (time && time < total && clean[time] == ' ')
					time++;
				source_end = log_source_end (clean, total, time);
				cleaned = row->line;
			}
			uint32_t first = row->part * columns;
			uint32_t shown = total - first;
			if (shown > columns)
				shown = columns;
			uint32_t glyph_row = divide (offset - slot * height, style.scale);
			draw_log_scanline (canvas, &style, pixels, margin, clean, first, shown, time, source_end, glyph_row);
		}
		if (sink && !sink (canvas, y))
			return 0;
	}
	return 1;
}
