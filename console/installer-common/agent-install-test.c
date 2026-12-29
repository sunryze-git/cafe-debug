/* Run in an empty temporary directory with the built IPX as input. */
#include <assert.h>
#include <stdint.h>
#include <string.h>

/* Give only the "stock" fixture the digest of upstream MochaPayload v0.2.5. */
static int mbedtls_sha256_ret (const uint8_t *data, size_t length, uint8_t *hash, int truncated)
{
	assert (!truncated);
	memset (hash, 0, 32);
	if (length == 5 && !memcmp (data, "stock", 5))
		memcpy (hash, "\x16\x92\x1b\x40\x59\xbd\xc4\x34\xb4\x81\xc1\x6e\xf8\x38\x0e\x16"
			      "\xc8\x9f\xf8\xb2\xad\x78\xda\x62\xd1\x9a\x2d\x37\x2d\x0b\xc5\x29",
			32);
	return 0;
}

#include "agent-install.h"

int main (int argc, char **argv)
{
	assert (argc == 2);
	size_t length;
	uint8_t *plugin = read_sd_file (argv[1], &length);
	assert (plugin && mkdir ("wiiu", 0700) == 0);
	AgentTarget target = { 0 };
	assert (prepare_target (".", &target));
	assert (mkdir ("wiiu/ios_plugins", 0700) == 0);
	assert (write_sd_file ("wiiu/ios_plugins/00core.ipx", (uint8_t *) "core", 4));
	assert (!strcmp (prepare_target (".", &target), STOCK_HELP));
	assert (mkdir ("wiiu/environments", 0700) == 0);
	assert (mkdir ("wiiu/environments/aroma", 0700) == 0);
	assert (mkdir ("wiiu/environments/aroma/modules", 0700) == 0);
	assert (mkdir ("wiiu/environments/aroma/modules/setup", 0700) == 0);
	assert (write_sd_file ("." MOCHA_PATH, (uint8_t *) "older", 5));
	assert (!strcmp (prepare_target (".", &target), STOCK_HELP));
	assert (write_sd_file ("." MOCHA_PATH, (uint8_t *) "stock", 5));
	assert (write_sd_file ("wiiu/ios_plugins/9smoke.ipx", (uint8_t *) "test", 4));
	assert (prepare_target (".", &target));
	assert (!remove ("wiiu/ios_plugins/9smoke.ipx"));
	assert (!prepare_target (".", &target));
	/* A download and confirmation can take place after the initial check. */
	assert (write_sd_file ("." MOCHA_PATH, (uint8_t *) "older", 5));
	assert (!install_agent (&target, plugin, length));
	assert (write_sd_file ("." MOCHA_PATH, (uint8_t *) "stock", 5));
	assert (write_sd_file ("wiiu/ios_plugins/9smoke.ipx", (uint8_t *) "test", 4));
	assert (!install_agent (&target, plugin, length));
	assert (!remove ("wiiu/ios_plugins/9smoke.ipx"));
	assert (!install_agent (&target, plugin, 0x220));
	plugin[19] = 20;
	assert (!install_agent (&target, plugin, length));
	plugin[19] = 40;
	assert (probe_file (NULL, "." IPX_PATH) == 0);
	assert (install_agent (&target, plugin, length) == 1);
	assert (installer_read_equals (&sd_files, "." IPX_PATH, plugin, length));
	assert (!prepare_target (".", &target));
	assert (target.previous && target.length == length);
	assert (install_agent (&target, plugin, length) == 1);
	assert (installer_read_equals (&sd_files, "." IPX_PATH ".00000000.bak", plugin, length));
	assert (installer_read_equals (&sd_files, "." MOCHA_PATH, (uint8_t *) "stock", 5));
	free (target.previous);
	free (plugin);
	puts ("SD migration, IPX validation, installation and backup checks passed");
}
