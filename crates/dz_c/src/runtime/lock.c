// --- a lock on a file, which keeps another program out (spec §14.4, T-1559) ------------------
//
// The system's own, so it is let go when the program that has it ends, however it ends. What is in
// the file is neither read nor changed, and it is not removed: one made again by the next program
// would be another file, with a lock of its own. 0 is none, with `io_last_error` set.

#if defined(_WIN32)
// One byte far past any file's end: Windows refuses a read and a write of a part that is locked, and
// elsewhere a lock is no more than what those who ask for it agree on.
static OVERLAPPED dz_lock_place(void) {
    OVERLAPPED at;
    memset(&at, 0, sizeof at);
    at.Offset = 0xfffffffeUL;
    at.OffsetHigh = 0x7fffffffUL;
    return at;
}

size_t dz_native_file_lock(dz_str path) {
    DZ_WITH_WPATH(path, L"", p);
    // Not shared for removing, so the file the lock is of is the one there until it is let go.
    const HANDLE h = CreateFileW(p, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_ALWAYS,
                                 FILE_ATTRIBUTE_NORMAL, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        dz_io_failed_windows();
        const DWORD a = GetFileAttributesW(p);
        if (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0) {
            errno = EISDIR;
            dz_io_failed();
        }
    }
    DZ_WPATH_DONE(p);
    if (h == INVALID_HANDLE_VALUE) { return 0; }
    OVERLAPPED at = dz_lock_place();
    if (!LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &at)) {
        dz_io_failed_windows();
        CloseHandle(h);
        return 0;
    }
    dz_io_ok();
    return (size_t)(uintptr_t)h;
}

void dz_native_file_unlock(size_t handle) {
    if (handle == 0) { return; }
    const HANDLE h = (HANDLE)(uintptr_t)handle;
    OVERLAPPED at = dz_lock_place();
    // Said, for Windows lets go of a closed file's locks when it comes to it.
    UnlockFileEx(h, 0, 1, 0, &at);
    CloseHandle(h);
}
#elif defined(__EMSCRIPTEN__)
// A page is the only program there is, and its disk its own: the lock is between its threads.
typedef struct dz_page_lock {
    struct dz_page_lock* next;
    dev_t device;
    ino_t file;
} dz_page_lock;
static pthread_mutex_t dz_page_locks_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t dz_page_locks_changed = PTHREAD_COND_INITIALIZER;
static dz_page_lock* dz_page_locks = NULL;

static bool dz_page_locked(const struct stat* what) {
    for (const dz_page_lock* l = dz_page_locks; l != NULL; l = l->next) {
        if (l->device == what->st_dev && l->file == what->st_ino) { return true; }
    }
    return false;
}

size_t dz_native_file_lock(dz_str path) {
    DZ_WITH_PATH(path, p);
    struct stat what;
    const int fd = open(p, O_RDWR | O_CREAT, 0666);
    const bool there = fd >= 0 && fstat(fd, &what) == 0;
    dz_page_lock* mine = there ? (dz_page_lock*)malloc(sizeof(dz_page_lock)) : NULL;
    if (mine == NULL) { dz_io_failed(); }
    if (fd >= 0) {
        DZ_WEB_KEPT_FD(fd);
        close(fd);
    }
    DZ_PATH_DONE(p);
    if (mine == NULL) { return 0; }
    mine->device = what.st_dev;
    mine->file = what.st_ino;
    pthread_mutex_lock(&dz_page_locks_lock);
    while (dz_page_locked(&what)) { pthread_cond_wait(&dz_page_locks_changed, &dz_page_locks_lock); }
    mine->next = dz_page_locks;
    dz_page_locks = mine;
    pthread_mutex_unlock(&dz_page_locks_lock);
    dz_io_ok();
    return (size_t)(uintptr_t)mine;
}

void dz_native_file_unlock(size_t handle) {
    if (handle == 0) { return; }
    dz_page_lock* mine = (dz_page_lock*)(uintptr_t)handle;
    pthread_mutex_lock(&dz_page_locks_lock);
    dz_page_lock** at = &dz_page_locks;
    while (*at != mine) { at = &(*at)->next; }
    *at = mine->next;
    pthread_cond_broadcast(&dz_page_locks_changed);
    pthread_mutex_unlock(&dz_page_locks_lock);
    free(mine);
}
#else
// `flock`, whose lock is the opened file's and not the program's: two threads keep each other out as
// two programs do. The handle is the descriptor and one, for 0 is one.
size_t dz_native_file_lock(dz_str path) {
    DZ_WITH_PATH(path, p);
    int fd = -1;
    for (;;) {
        fd = open(p, O_RDWR | O_CREAT | O_CLOEXEC, 0666);
        // One that may only be read can be locked all the same.
        if (fd < 0 && (errno == EACCES || errno == EROFS)) { fd = open(p, O_RDONLY | O_CLOEXEC); }
        if (fd < 0) { break; }
        int got = flock(fd, LOCK_EX);
        while (got != 0 && errno == EINTR) { got = flock(fd, LOCK_EX); }
        struct stat mine;
        struct stat there;
        if (got != 0 || fstat(fd, &mine) != 0) {
            const int why = errno;
            close(fd);
            errno = why;
            fd = -1;
            break;
        }
        if (stat(p, &there) == 0 && mine.st_dev == there.st_dev && mine.st_ino == there.st_ino) { break; }
        // Removed or replaced while this waited: the next one to ask would lock another file.
        close(fd);
    }
    if (fd < 0) { dz_io_failed(); }
    DZ_PATH_DONE(p);
    if (fd < 0) { return 0; }
    dz_io_ok();
    return (size_t)fd + 1;
}

void dz_native_file_unlock(size_t handle) {
    if (handle != 0) { close((int)(handle - 1)); }
}
#endif

