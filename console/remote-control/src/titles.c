#include "titles.h"

#include <string.h>

#include <coreinit/debug.h>
#include <coreinit/mcp.h>
#include <coreinit/memory.h>
#include <memory/mappedmemory.h>
#include <nn/acp/client.h>
#include <nn/acp/title.h>
#include <rpxloader/rpxloader.h>
#include <sysapp/launch.h>

#include "wire.h"

#define ALIGNMENT 0x40
#define TITLE_TYPE_GAME 0x00050000
#define TITLE_TYPE_DEMO 0x00050002
#define TITLE_TYPE_SYSTEM 0x00050010

static bool can_start_files;

void titles_init (void)
{
	RPXLoaderStatus status = RPXLoader_InitLibrary ();
	can_start_files = status == RPX_LOADER_RESULT_SUCCESS;
	if (!can_start_files)
		OSReport ("remote-control: no RPXLoader: %s\n", RPXLoader_GetStatusStr (status));
}

/* Only what starts by itself. The account apps (MCP_APP_TYPE_ACCOUNT_APPS) expect arguments from the system: without
 * them, Notifications does not start and leaves an error that only a restart ends, and User Settings crashes. */
static bool title_kind (const MCPTitleListType *title, uint32_t *kind)
{
	if (title->appType == MCP_APP_TYPE_GAME_WII) {
		*kind = TITLE_KIND_WII;
		return true;
	}
	switch (title->titleId >> 32) {
	case TITLE_TYPE_GAME: *kind = TITLE_KIND_GAME; return true;
	case TITLE_TYPE_DEMO: *kind = TITLE_KIND_DEMO; return true;
	case TITLE_TYPE_SYSTEM:
		*kind = TITLE_KIND_SYSTEM;
		return title->appType == MCP_APP_TYPE_SYSTEM_MENU || title->appType == MCP_APP_TYPE_SYSTEM_APPS || title->appType == MCP_APP_TYPE_SYSTEM_SETTINGS;
	default: return false;
	}
}

static bool listed (const TitleList *list, uint64_t id)
{
	for (uint32_t i = 0; i < list->count; i++)
		if (list->titles[i].id == id)
			return true;
	return false;
}

/* One storage at a time and not with MCP_TitleList or MCP_DEVICE_TYPE_AUTO: in the Wii U Menu, the plugin
 * homebrew_on_menu appends the SD card's programs to those lists without checking the buffer's size. */
static bool read_titles (int32_t mcp, MCPTitleListType *titles, uint32_t capacity, uint32_t *count)
{
	static const MCPDeviceType devices[] = { MCP_DEVICE_TYPE_ODD, MCP_DEVICE_TYPE_MLC, MCP_DEVICE_TYPE_USB };
	*count = 0;
	for (size_t i = 0; i < sizeof devices / sizeof *devices && *count < capacity; i++) {
		uint32_t found = 0;
		if (MCP_TitleListByDeviceType (mcp, devices[i], &found, titles + *count, (capacity - *count) * sizeof *titles) < 0)
			return false;
		*count += found;
	}
	return *count <= capacity;
}

bool titles_load (TitleList *list)
{
	memset (list, 0, sizeof *list);
	int32_t mcp = MCP_Open ();
	if (mcp < 0)
		return false;
	int32_t installed = MCP_TitleCount (mcp);
	uint32_t capacity = installed > 0 ? installed : 0, found;
	MCPTitleListType *all = capacity ? MEMAllocFromMappedMemoryEx (capacity * sizeof *all, ALIGNMENT) : NULL;
	list->titles = capacity ? MEMAllocFromMappedMemoryEx (capacity * sizeof (Title), ALIGNMENT) : NULL;
	bool loaded = all && list->titles && read_titles (mcp, all, capacity, &found);
	MCP_Close (mcp);
	for (uint32_t i = 0; loaded && i < found; i++) {
		uint32_t kind;
		if (title_kind (&all[i], &kind) && !listed (list, all[i].titleId))
			list->titles[list->count++] = (Title) { all[i].titleId, kind };
	}
	if (all)
		MEMFreeToMappedMemory (all);
	if (!loaded)
		titles_free (list);
	return loaded;
}

void titles_free (TitleList *list)
{
	if (list->titles)
		MEMFreeToMappedMemory (list->titles);
	memset (list, 0, sizeof *list);
}

void title_name (uint64_t id, char name[TITLE_NAME_SIZE])
{
	name[0] = 0;
	ACPMetaXml *meta = MEMAllocFromMappedMemoryEx (sizeof *meta, ALIGNMENT);
	if (!meta)
		return;
	memset (meta, 0, sizeof *meta);
	ACPInitialize ();
	if (ACPGetTitleMetaXml (id, meta) == ACP_RESULT_SUCCESS) {
		const char *found = meta->shortname_en[0] ? meta->shortname_en : meta->shortname_ja;
		strncpy (name, found, TITLE_NAME_SIZE - 1);
		name[TITLE_NAME_SIZE - 1] = 0;
	}
	ACPFinalize ();
	MEMFreeToMappedMemory (meta);
}

void program_path (char path[PROGRAM_PATH_SIZE])
{
	if (!can_start_files || RPXLoader_GetPathOfRunningExecutable (path, PROGRAM_PATH_SIZE) != RPX_LOADER_RESULT_SUCCESS)
		path[0] = 0;
	path[PROGRAM_PATH_SIZE - 1] = 0;
}

bool program_in_front (void)
{
	uint32_t address, size;
	return OSGetForegroundBucket (&address, &size);
}

void title_start (uint64_t id)
{
	if (id)
		SYSLaunchTitle (id);
	else
		SYSLaunchMenu ();
}

void program_start (const char *path)
{
	RPXLoaderStatus status = RPXLoader_LaunchHomebrew (path);
	if (status != RPX_LOADER_RESULT_SUCCESS)
		OSReport ("remote-control: cannot start %s: %s\n", path, RPXLoader_GetStatusStr (status));
}
