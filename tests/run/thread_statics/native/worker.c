#include "worker.h"

#include <stddef.h>

/* C, not C++ (D-0145): the operating system's threads, POSIX's or Windows'. */
#define WORKER_COUNT 4
#define BLOCK_COUNT 512

typedef struct Job {
    void (*entry)(struct Job*);
    void (*work)(int);
    void* (*allocate)(int);
    void (*release)(void*, int);
    void** blocks;
    int id;
} Job;

#ifdef _WIN32
#include <windows.h>
typedef HANDLE Thread;

static DWORD WINAPI thread_main(LPVOID p) {
    Job* job = (Job*)p;
    job->entry(job);
    return 0;
}

static void start(Thread* t, Job* job) {
    *t = CreateThread(NULL, 0, thread_main, job, 0, NULL);
}

static void join(Thread t) {
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}
#else
#include <pthread.h>
typedef pthread_t Thread;

static void* thread_main(void* p) {
    Job* job = (Job*)p;
    job->entry(job);
    return NULL;
}

static void start(Thread* t, Job* job) {
    pthread_create(t, NULL, thread_main, job);
}

static void join(Thread t) {
    pthread_join(t, NULL);
}
#endif

static void call_work(Job* job) {
    job->work(job->id);
}

void run_worker(void (*work)(int), int id) {
    Job job = { call_work, work, NULL, NULL, NULL, id };
    Thread t;
    start(&t, &job);
    join(t);
}

/* Each block is released at once and allocated again, the second kept. */
static void allocate_blocks(Job* job) {
    for (int index = 0; index < BLOCK_COUNT; ++index) {
        job->release(job->allocate(index), index);
        job->blocks[index] = job->allocate(index);
    }
}

static void release_blocks(Job* job) {
    for (int index = 0; index < BLOCK_COUNT; ++index) {
        job->release(job->blocks[index], index);
    }
}

void exchange_allocations(void* (*allocate)(int), void (*release)(void*, int)) {
    static void* blocks[WORKER_COUNT][BLOCK_COUNT];
    Job jobs[WORKER_COUNT];
    Thread workers[WORKER_COUNT];

    for (int id = 0; id < WORKER_COUNT; ++id) {
        Job job = { allocate_blocks, NULL, allocate, release, blocks[id], id };
        jobs[id] = job;
        start(&workers[id], &jobs[id]);
    }
    for (int id = 0; id < WORKER_COUNT; ++id) {
        join(workers[id]);
    }

    /* Each thread releases the blocks the next one allocated. */
    for (int id = 0; id < WORKER_COUNT; ++id) {
        Job job = { release_blocks, NULL, allocate, release, blocks[(id + 1) % WORKER_COUNT], id };
        jobs[id] = job;
        start(&workers[id], &jobs[id]);
    }
    for (int id = 0; id < WORKER_COUNT; ++id) {
        join(workers[id]);
    }
}
