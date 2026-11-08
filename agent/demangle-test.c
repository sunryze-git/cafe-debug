/* Host-only test of demangle.c: demangle-test, exits non-zero on the first wrong result */
#include <stdio.h>
#include <string.h>

#include "demangle.h"

static const char *const cases[][2] = {
	{ "_Z40my_HBM_NN_ACP_ACPGetTitleMetaXmlByDevicejjP10ACPMetaXml", "my_HBM_NN_ACP_ACPGetTitleMetaXmlByDevice" },
	{ "_ZN3Foo3barEv", "Foo::bar" },
	{ "_ZNK3Foo3barEv", "Foo::bar" },
	{ "_ZN3Foo3Bar3bazEv", "Foo::Bar::baz" },
	{ "_ZN3FooC1Ev", "Foo::Foo" },
	{ "_ZN3FooC2Ev", "Foo::Foo" },
	{ "_ZN3FooD0Ev", "Foo::~Foo" },
	{ "_ZN3FooD2Ev", "Foo::~Foo" },
	{ "_ZN3fooIiE3barEv", "foo" },
	{ "_ZN3Foo3barIiEEvT_", "Foo::bar" },
	{ "_ZSt4cout", "_ZSt4cout" },
	{ "_ZN9Container4pushEi", "Container::push" },
	{ "_Z99short", "_Z99short" },
	{ "neighborChanged__9DoorBlockFPC10BlockStateP5LevelRC8BlockPosP5BlockT3", "DoorBlock::neighborChanged" },
	{ "neighborChanged__5LevelFRC8BlockPosP5BlockT1", "Level::neighborChanged" },
	{ "updateNeighborsAt__5LevelFRC8BlockPosP5Blockb", "Level::updateNeighborsAt" },
	{ "main__15MinecraftServerSFLPv", "MinecraftServer::main" },
	{ "tick__11ServerLevelFv", "ServerLevel::tick" },
	{ "entryPoint__13C4JThreadImplSFiPv", "C4JThreadImpl::entryPoint" },
	{ "run__15MinecraftServerFLPv", "MinecraftServer::run" },
	{ "__ct__9DoorBlockFv", "DoorBlock::DoorBlock" },
	{ "__dt__9DoorBlockFv", "DoorBlock::~DoorBlock" },
	{ "get__Q23foo3barCFv", "foo::bar::get" },
	{ "name__Fv", "name" },
	{ "__ct__FPv", "__ct" },
	{ "__wut_fsa_read", "__wut_fsa_read" },
	{ "__wut__abort", "__wut__abort" },
	{ "__syscall_assert_func", "__syscall_assert_func" },
	{ "GX2_OVERLAY_FrameDone", "GX2_OVERLAY_FrameDone" },
	{ ".text", ".text" },
	{ "$TEXT", "$TEXT" },
	{ "", "" },
};

int main (void)
{
	int failures = 0;
	for (unsigned i = 0; i < sizeof cases / sizeof *cases; i++) {
		char out[128];
		demangle (cases[i][0], out, sizeof out);
		if (strcmp (out, cases[i][1])) {
			printf ("FAIL %s\n  got  %s\n  want %s\n", cases[i][0], out, cases[i][1]);
			failures++;
		}
	}
	char small[8];
	demangle ("_ZN3Foo3barEv", small, sizeof small);
	if (strcmp (small, "_ZN3Foo")) {
		printf ("FAIL small buffer: %s\n", small);
		failures++;
	}
	printf (failures ? "%d failed\n" : "demangle: all passed\n", failures);
	return failures != 0;
}
