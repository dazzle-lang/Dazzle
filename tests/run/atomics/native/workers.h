#ifndef WORKERS_H
#define WORKERS_H

#ifdef __cplusplus
extern "C" {
#endif

/* Runs `work(id)` on `count` threads at once and returns when all have finished: what makes
   the test concurrent, from outside Dazzle, so the run-time half of the check is tested
   apart from Dazzle's own threads. */
void run_workers(void (*work)(int), int count);

#ifdef __cplusplus
}
#endif

#endif
