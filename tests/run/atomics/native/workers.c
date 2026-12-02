#include "workers.h"

#include <stdlib.h>

/* C, not C++ (D-0145): the operating system's threads, POSIX's or Windows'. */
typedef struct Job {
    void (*work)(int);
    int id;
} Job;

#ifdef _WIN32
#include <windows.h>

static DWORD WINAPI run_job(LPVOID p) {
    Job* job = (Job*)p;
    job->work(job->id);
    return 0;
}

void run_workers(void (*work)(int), int count) {
    Job* jobs = (Job*)calloc((size_t)count, sizeof *jobs);
    HANDLE* threads = (HANDLE*)calloc((size_t)count, sizeof *threads);
    for (int id = 0; id < count; ++id) {
        jobs[id].work = work;
        jobs[id].id = id;
        threads[id] = CreateThread(NULL, 0, run_job, &jobs[id], 0, NULL);
    }
    for (int id = 0; id < count; ++id) {
        WaitForSingleObject(threads[id], INFINITE);
        CloseHandle(threads[id]);
    }
    free(threads);
    free(jobs);
}
#else
#include <pthread.h>

static void* run_job(void* p) {
    Job* job = (Job*)p;
    job->work(job->id);
    return NULL;
}

void run_workers(void (*work)(int), int count) {
    Job* jobs = (Job*)calloc((size_t)count, sizeof *jobs);
    pthread_t* threads = (pthread_t*)calloc((size_t)count, sizeof *threads);
    for (int id = 0; id < count; ++id) {
        jobs[id].work = work;
        jobs[id].id = id;
        pthread_create(&threads[id], NULL, run_job, &jobs[id]);
    }
    for (int id = 0; id < count; ++id) {
        pthread_join(threads[id], NULL);
    }
    free(threads);
    free(jobs);
}
#endif
