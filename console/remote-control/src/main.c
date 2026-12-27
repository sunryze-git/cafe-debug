/* Lets a PC see and use the running program: screenshots of the TV and the GamePad, GamePad input, and starting
 * another program.
 * Anyone on the network can connect, so it is off until it is turned on in Aroma's plugin menu. */
#include <stdbool.h>

#include <coreinit/debug.h>
#include <wups.h>
#include <wups/config/WUPSConfigItemBoolean.h>

#include "server.h"
#include "titles.h"

WUPS_PLUGIN_NAME ("Cafe Debug remote control");
WUPS_PLUGIN_DESCRIPTION ("Screenshots, GamePad input and starting programs for cafe-debug on the PC.");
WUPS_PLUGIN_VERSION ("v0.2");
WUPS_PLUGIN_AUTHOR ("sunryze");
WUPS_PLUGIN_LICENSE ("GPL");

WUPS_USE_STORAGE ("cafe-debug-remote-control");

#define ENABLED_KEY "enabled"

static bool enabled;

static void apply (void)
{
	if (enabled)
		server_start ();
	else
		server_stop ();
}

static void enabled_changed (ConfigItemBoolean *item, bool value)
{
	(void) item;
	enabled = value;
	WUPSStorageAPI_StoreBool (NULL, ENABLED_KEY, enabled);
}

static WUPSConfigAPICallbackStatus menu_opened (WUPSConfigCategoryHandle root)
{
	return WUPSConfigItemBoolean_AddToCategory (root, ENABLED_KEY, "Allow control from the network", false, enabled,
						    enabled_changed)
			       == WUPSCONFIG_API_RESULT_SUCCESS
		       ? WUPSCONFIG_API_CALLBACK_RESULT_SUCCESS
		       : WUPSCONFIG_API_CALLBACK_RESULT_ERROR;
}

static void menu_closed (void)
{
	WUPSStorageAPI_SaveStorage (false);
	apply ();
}

INITIALIZE_PLUGIN ()
{
	WUPSConfigAPIOptionsV1 options = { .name = "Cafe Debug remote control" };
	if (WUPSConfigAPI_Init (options, menu_opened, menu_closed) != WUPSCONFIG_API_RESULT_SUCCESS)
		OSReport ("remote-control: cannot add the settings\n");
	if (WUPSStorageAPI_GetBool (NULL, ENABLED_KEY, &enabled) != WUPS_STORAGE_ERROR_SUCCESS)
		enabled = false;
	titles_init ();
}

ON_APPLICATION_START ()
{
	server_reset ();
	apply ();
}

ON_APPLICATION_REQUESTS_EXIT ()
{
	server_stop ();
}

/* A program that ends by itself is not asked to exit first */
ON_APPLICATION_ENDS ()
{
	server_stop ();
}
