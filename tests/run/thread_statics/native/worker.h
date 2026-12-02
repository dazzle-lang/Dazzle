#ifndef WORKER_H
#define WORKER_H

#ifdef __cplusplus
extern "C" {
#endif

/* Runs `work(id)` on a thread of its own and returns when it has finished. */
void run_worker(void (*work)(int), int id);

/* Four threads each allocate blocks; four more each release another thread's: memory that
   one thread allocated and a different one freed. */
void exchange_allocations(void* (*allocate)(int), void (*release)(void*, int));

#ifdef __cplusplus
}
#endif

#endif
