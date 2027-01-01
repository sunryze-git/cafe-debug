#pragma once
#include "sd-files.h"

#define IPX_PATH "/wiiu/ios_plugins/9cafe.ipx"
#define MOCHA_PATH "/wiiu/environments/aroma/modules/setup/00_mocha.rpx"
#define STOCK_HELP "Restore stock Aroma MochaPayload v0.2.5 on a PC at SD:" MOCHA_PATH

typedef struct {
	const char *root;
	char path[512];
	uint8_t *previous;
	size_t length;
	uint8_t hash[32];
} AgentTarget;

static int sd_path (char path[512], const char *root, const char *suffix)
{
	int length = snprintf (path, 512, "%s%s", root, suffix);
	return length > 0 && length < 512;
}

/* Both upstream archives (v0.2.5 and MochaPayload-20260419-100518) contain this
 * 00_mocha.rpx. An arbitrary RPX can have compressed sections, so a string search
 * cannot rule out the bundled agent. Never replace Aroma from the console. */
static const char *check_boot_files (const char *root)
{
	static const uint8_t stock[32] = {
		0x16, 0x92, 0x1b, 0x40, 0x59, 0xbd, 0xc4, 0x34, 0xb4, 0x81, 0xc1, 0x6e, 0xf8, 0x38, 0x0e, 0x16,
		0xc8, 0x9f, 0xf8, 0xb2, 0xad, 0x78, 0xda, 0x62, 0xd1, 0x9a, 0x2d, 0x37, 0x2d, 0x0b, 0xc5, 0x29
	};
	char path[512];
	if (!(sd_path (path, root, "/wiiu/ios_plugins/00core.ipx") && probe_file (NULL, path) == 1)
	    && !(sd_path (path, root, "/wiiu/ios_plugins/wafel_core.ipx") && probe_file (NULL, path) == 1))
		return "No Stroopwafel core on SD. Check wiiu/ios_plugins.";
	if (!sd_path (path, root, "/wiiu/ios_plugins/9smoke.ipx") || probe_file (NULL, path) != 0)
		return "Remove 9smoke.ipx on a PC before installing the agent.";
	if (!sd_path (path, root, MOCHA_PATH))
		return STOCK_HELP;
	size_t length;
	uint8_t *module = read_sd_file (path, &length);
	if (!module)
		return STOCK_HELP;
	uint8_t hash[32];
	int known = mbedtls_sha256_ret (module, length, hash, 0) == 0 && !memcmp (hash, stock, sizeof stock);
	free (module);
	return known ? NULL : STOCK_HELP;
}

static const char *prepare_target (const char *root, AgentTarget *target)
{
	if (!root || !root[0] || !sd_path (target->path, root, IPX_PATH))
		return "Cannot find the SD card.";
	target->root = root;
	const char *error = check_boot_files (root);
	if (error)
		return error;
	int state = probe_file (NULL, target->path);
	if (state == 1) {
		target->previous = read_sd_file (target->path, &target->length);
		if (!target->previous || mbedtls_sha256_ret (target->previous, target->length, target->hash, 0))
			return "Cannot read the installed 9cafe.ipx.";
	} else if (state < 0)
		return "Cannot check the installed 9cafe.ipx.";
	return NULL;
}

static uint32_t elf_word (const uint8_t *p)
{
	return (uint32_t) p[0] << 24 | (uint32_t) p[1] << 16 | (uint32_t) p[2] << 8 | p[3];
}

static int install_agent (const AgentTarget *target, const uint8_t *data, size_t length)
{
	/* The two program headers and entry vector lie in the file. Reject an RPX,
	 * a raw binary or a truncated plugin even when it was packaged by mistake. */
	static const uint8_t ident[] = { 0x7f, 'E', 'L', 'F', 1, 2, 1 };
	if (length < 0x220 || memcmp (data, ident, sizeof ident) || elf_word (data + 16) != 0x00030028
	    || elf_word (data + 24) != 0x200 || elf_word (data + 28) != 52 || elf_word (data + 42) != 0x00200002
	    || data[0x200] != 0xea || data[0x204] != 0xea)
		return 0;
	const uint8_t *load = data + 52, *dynamic = load + 32;
	uint32_t size = elf_word (load + 16), offset = elf_word (dynamic + 4);
	if (elf_word (load) != 1 || elf_word (load + 4) || elf_word (load + 8) || size < 0x220 || size > length
	    || length > elf_word (load + 20) || elf_word (dynamic) != 2 || offset != elf_word (dynamic + 8)
	    || offset >= size || elf_word (dynamic + 16) > size - offset)
		return 0;
	/* The standalone installer may have spent minutes awaiting confirmation and downloading. */
	if (check_boot_files (target->root))
		return 0;
	char backup[560], staged[520];
	snprintf (backup, sizeof backup, "%s.%02x%02x%02x%02x.bak", target->path, target->hash[0],
		  target->hash[1], target->hash[2], target->hash[3]);
	snprintf (staged, sizeof staged, "%s.new", target->path);
	return installer_replace (&sd_files, target->path, staged, backup, target->previous, target->length,
				  data, length);
}
