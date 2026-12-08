#ifndef MEMORY_H
#define MEMORY_H

#ifdef __cplusplus
extern "C" {
#endif

/* The address space the process has reserved, the memory it has committed (what the system
   counts against it), and the memory it has resident (in RAM), in MiB. */
int reserved_mib(void);
int committed_mib(void);
int resident_mib(void);

/* Whether this system shows memory the region stack gives back as no longer the process's,
   in `committed_mib` and `resident_mib`: 1 on Linux and Windows, 0 on macOS and under a
   sanitizer. */
int shows_pages_given_back(void);

#ifdef __cplusplus
}
#endif

#endif
