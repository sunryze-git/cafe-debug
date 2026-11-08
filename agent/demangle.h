/* Readable names for C++ symbols mangled by the Itanium ABI or by CodeWarrior, without allocation */
#pragma once
#include <stdint.h>

/* Writes the readable form of name to out, or name itself when it is not a mangled name or only partly
 * understood in an unexpected way. Output is always terminated. */
void demangle (const char *name, char *out, uint32_t capacity);
