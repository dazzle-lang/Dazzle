#ifndef THREADS_H
#define THREADS_H

#ifdef __cplusplus
extern "C" {
#endif

/* Runs `work(i)` for each `i` below `count`, each on a thread of its own that this starts
   and joins before the next: threads Dazzle did not start. */
void run_threads(void (*work)(int), int count);

/* The most address space the process had reserved, in MiB, as one of those threads was
   about to end: after `work` returned, before the thread's own statics were dropped. */
int reserved_mib_in_thread(void);

/* The address space the process has reserved, and the memory it has committed, in MiB. */
int reserved_mib(void);
int committed_mib(void);

/* Whether `committed_mib` is what the program holds: 0 under AddressSanitizer, whose
   quarantine and shadow memory keep what the program gave back. */
int measures_memory(void);

#ifdef __cplusplus
}
#endif

#endif
