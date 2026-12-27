/* Answers remote-control clients on TCP port 7972, one at a time, from a thread of the running program */
#pragma once

/* Both do nothing when the server is already in that state */
void server_start (void);
void server_stop (void);
/* Forgets the last program's thread, input and frames. Call it once when a program starts */
void server_reset (void);
