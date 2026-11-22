/* TCP sockets through IOSU's socket resource manager, which runs in another process: every buffer a
 * call hands it comes from the heap the processes share. Results are the manager's: negative on failure. */
#pragma once
#include <stdint.h>

#define NET_WOULD_BLOCK (-0xafffa)
#define NET_FAILED (-1)
#define NET_NO_MEMORY (-100)

#define SOCKET_LEVEL (-1)
#define SOCKET_REUSE_ADDRESS 0x4
#define SOCKET_NON_BLOCKING 0x1016
#define TCP_LEVEL 6
#define TCP_NO_DELAY 0x2004

/* Waits until /dev/socket opens */
void net_open (void);
int net_socket (void);
int net_close (int socket);
int net_set_option (int socket, int level, int option, int value);
int net_bind (int socket, uint16_t port);
int net_listen (int socket, int backlog);
int net_accept (int socket);

/* Bytes received, 0 when the peer closed, or negative */
int net_recv (int socket, void *buffer, uint32_t length);

/* Sends everything or fails; a non-blocking socket that takes nothing for a few seconds fails */
int net_send_all (int socket, const void *buffer, uint32_t length);
