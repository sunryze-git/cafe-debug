#include "demangle.h"

#define MAX_COMPONENTS 8

typedef struct {
	const char *text;
	uint32_t length;
	int destructor;
} Component;

typedef struct {
	char *data;
	uint32_t capacity, length;
	int overflow;
} Output;

static int is_digit (char c)
{
	return c >= '0' && c <= '9';
}

static void put (Output *out, const char *text, uint32_t length)
{
	for (uint32_t i = 0; i < length; i++) {
		if (out->length + 1 >= out->capacity) {
			out->overflow = 1;
			return;
		}
		out->data[out->length++] = text[i];
	}
}

static uint32_t string_length (const char *text)
{
	uint32_t n = 0;
	while (text[n])
		n++;
	return n;
}

static void put_qualified (Output *out, const Component *components, uint32_t count)
{
	for (uint32_t i = 0; i < count; i++) {
		if (i)
			put (out, "::", 2);
		if (components[i].destructor)
			put (out, "~", 1);
		put (out, components[i].text, components[i].length);
	}
}

/* "<length><name>" */
static int read_component (const char **p, Component *component)
{
	uint32_t length = 0;
	if (!is_digit (**p))
		return 0;
	while (is_digit (**p) && length < 1000)
		length = length * 10 + *(*p)++ - '0';
	if (!length)
		return 0;
	for (uint32_t i = 0; i < length; i++)
		if (!(*p)[i])
			return 0;
	component->text = *p;
	component->length = length;
	component->destructor = 0;
	*p += length;
	return 1;
}

/* _Z<length><name> and _ZN[K][V][r]<length><name>...[C1|D0]...E. Templates, substitutions and
 * operators end the decoded part. */
static int demangle_itanium (const char *name, Output *out)
{
	const char *p = name + 2;
	Component components[MAX_COMPONENTS];
	uint32_t count = 0;
	if (*p == 'L')
		p++;
	if (*p != 'N') {
		if (!read_component (&p, &components[0]))
			return 0;
		put_qualified (out, components, 1);
		return 1;
	}
	for (p++; *p == 'K' || *p == 'V' || *p == 'r';)
		p++;
	while (*p && *p != 'E' && count < MAX_COMPONENTS) {
		if (is_digit (*p)) {
			if (!read_component (&p, &components[count]))
				break;
		} else if (count && *p == 'C' && p[1] >= '1' && p[1] <= '3') {
			components[count] = components[count - 1];
			p += 2;
		} else if (count && *p == 'D' && p[1] >= '0' && p[1] <= '2') {
			components[count] = components[count - 1];
			components[count].destructor = 1;
			p += 2;
		} else {
			break;
		}
		count++;
	}
	if (!count)
		return 0;
	put_qualified (out, components, count);
	return 1;
}

/* name__<length><Class>[C][S]F..., name__Q<count><length><a><length><b>[C][S]F... and name__F... */
static int demangle_codewarrior (const char *name, Output *out)
{
	uint32_t separator = 0;
	for (uint32_t i = 1; name[i] && !separator; i++)
		if (name[i] == '_' && name[i + 1] == '_'
		    && (is_digit (name[i + 2]) || name[i + 2] == 'Q' || name[i + 2] == 'F'))
			separator = i;
	if (!separator)
		return 0;

	Component components[MAX_COMPONENTS + 1];
	uint32_t count = 0;
	const char *p = name + separator + 2;
	if (is_digit (*p)) {
		if (!read_component (&p, &components[count++]))
			return 0;
	} else if (*p == 'Q') {
		uint32_t classes = p[1] - '0';
		if (!is_digit (p[1]) || !classes || classes > MAX_COMPONENTS)
			return 0;
		for (p += 2; classes; classes--)
			if (!read_component (&p, &components[count++]))
				return 0;
	}
	while (*p == 'C' || *p == 'S')
		p++;
	if (*p != 'F')
		return 0;

	Component function = { name, separator, 0 };
	int constructor = separator == 4 && name[0] == '_' && name[1] == '_' && name[2] == 'c' && name[3] == 't';
	int destructor = separator == 4 && name[0] == '_' && name[1] == '_' && name[2] == 'd' && name[3] == 't';
	if ((constructor || destructor) && count) {
		function = components[count - 1];
		function.destructor = destructor;
	}
	components[count++] = function;
	put_qualified (out, components, count);
	return 1;
}

static int starts_with (const char *text, const char *prefix)
{
	while (*prefix)
		if (*text++ != *prefix++)
			return 0;
	return 1;
}

void demangle (const char *name, char *out, uint32_t capacity)
{
	Output output = { out, capacity, 0, 0 };
	int decoded = starts_with (name, "_Z") ? demangle_itanium (name, &output) : demangle_codewarrior (name, &output);
	if (!decoded || output.overflow) {
		output.length = 0;
		put (&output, name, string_length (name));
	}
	out[output.length < capacity ? output.length : capacity - 1] = 0;
}
