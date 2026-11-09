# Agent

The toolkit's IOSU code: a thread in IOS-MCP that shows a crash screen on the TV and the GamePad after a PowerPC crash. It is linked by `agent.ld` into the toolkit's code region (`0x05120000`, 0x20000 bytes) and installed at every boot by `InstallToolkit()` in the fork of MochaPayload (`mochapayload/source/toolkit.cpp`), which `scripts/build-mochapayload.sh` builds it into. The screen thread (`screen.c`) starts a second thread, the TCP server on port 7970 (`server.c`, on the sockets of `net.c`; `docs/app.md` has the protocol), with its own stack in `agent.ld`. `mcp.h` holds MCP's addresses and system call stubs. `scripts/preview-crash-screen.sh` runs the demangler test (`demangle-test.c`, host only) and renders the screen on the PC from saved syslog text at 1080, 720 and 480 lines.

The fonts are Spleen, Copyright (c) 2018-2026 Frederic Cambus, under the BSD 2-clause license.
