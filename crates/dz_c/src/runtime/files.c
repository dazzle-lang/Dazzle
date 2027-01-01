// --- files and directories (spec §14.4) --------------------------------------------
//
// As the C++ runtime's: a file's handle is the `FILE*` as a number, a directory's its state,
// and 0 is none. `std::IoError`'s values. Each thread's own, as the C++ shim's.

enum { IO_OK = 0, IO_NOT_FOUND = 1, IO_PERMISSION_DENIED = 2, IO_ALREADY_EXISTS = 3,
       IO_INVALID_DATA = 4, IO_OTHER = 5 };

// `(&str)?` and `f64?` as the program's file spells them: the same tags and members, so the
// same types across the two files (C11 6.2.7), as `sl_u8` is.
struct opt_str { bool has; dz_str value; };
struct opt_f64 { bool has; double value; };
struct opt_f32 { bool has; float value; };

static struct opt_str dz_some_str(dz_str v) { struct opt_str o; o.has = true; o.value = v; return o; }
static struct opt_str dz_no_str(void) { struct opt_str o; memset(&o, 0, sizeof o); return o; }

static _Thread_local uint32_t g_last_error = IO_OK;
// What the system called it: an `errno`, or under `g_last_windows` a `GetLastError`.
static _Thread_local unsigned long g_last_number = 0;
#if defined(_WIN32)
static _Thread_local bool g_last_windows = false;
#endif

// Failures the system did not give: a call on a file that is not open, and the ones of `process.c`.
#define DZ_IO_NOT_OPEN 0xffffffffUL
#define DZ_IO_NO_PROGRAM 0xfffffffeUL
#define DZ_IO_SCRIPT 0xfffffffdUL
#define DZ_IO_PAGE 0xfffffffcUL

uint32_t dz_native_io_last_error(void) { return g_last_error; }

static void dz_io_number(unsigned long n) {
    g_last_number = n;
#if defined(_WIN32)
    g_last_windows = false;
#endif
}

static bool dz_io_not_open(void) {
    g_last_error = IO_OTHER;
    dz_io_number(DZ_IO_NOT_OPEN);
    return false;
}

static bool dz_io_ok(void) {
    g_last_error = IO_OK;
    return true;
}

static bool dz_io_failed(void) {
    dz_io_number((unsigned long)errno);
    switch (errno) {
        case ENOENT:
        case ENOTDIR: g_last_error = IO_NOT_FOUND; break;
        case EACCES:
        case EPERM:
        case EISDIR:  // A folder where a file should be: `EACCES` on Windows.
        case EROFS: g_last_error = IO_PERMISSION_DENIED; break;
        case EEXIST: g_last_error = IO_ALREADY_EXISTS; break;
        default: g_last_error = IO_OTHER; break;
    }
    return false;
}

// The file of a handle, for a call that may fail. `errno` starts at 0: Windows's C libraries leave
// it as it was when a file not open for reading is read, and the last failure of something else, a
// file not found, was taken for this one's (T-1263).
static FILE* dz_as_file(size_t handle) {
    errno = 0;
    return (FILE*)(uintptr_t)handle;
}

// Why the last call failed, for the end of a message (T-0886). In words of our own, so that they are
// the same on every system and in no other language than the rest of the message; a failure with
// none is given by its number.
dz_str dz_native_io_last_reason(void) {
    const char* why = NULL;
#if defined(_WIN32)
    if (g_last_windows) {
        switch (g_last_number) {
            case ERROR_FILE_NOT_FOUND:
            case ERROR_PATH_NOT_FOUND: why = "there is no such file or folder"; break;
            case ERROR_INVALID_DRIVE:
            case ERROR_BAD_NETPATH: why = "there is no such folder"; break;
            case ERROR_DIRECTORY: why = "it is not a folder"; break;
            case ERROR_INVALID_NAME: why = "no file can have that name"; break;
            case ERROR_ACCESS_DENIED: why = "permission denied"; break;
            case ERROR_SHARING_VIOLATION:
            case ERROR_LOCK_VIOLATION: why = "it is in use"; break;
            case ERROR_CURRENT_DIRECTORY: why = "a program is running in it"; break;
            case ERROR_WRITE_PROTECT: why = "the disk is read-only"; break;
            case ERROR_NOT_SAME_DEVICE: why = "the other is on another disk"; break;
            case ERROR_ALREADY_EXISTS:
            case ERROR_FILE_EXISTS: why = "it already exists"; break;
            case ERROR_DIR_NOT_EMPTY: why = "the folder is not empty"; break;
            case ERROR_HANDLE_DISK_FULL:
            case ERROR_DISK_FULL: why = "the disk is full"; break;
            case ERROR_BROKEN_PIPE:
            case ERROR_NO_DATA: why = "what was reading it has ended"; break;
            case ERROR_TOO_MANY_OPEN_FILES: why = "too many files are open"; break;
            case ERROR_FILENAME_EXCED_RANGE: why = "the name is too long"; break;
            case ERROR_BAD_EXE_FORMAT: why = "it is not a program of this system"; break;
            case ERROR_ELEVATION_REQUIRED: why = "it is run only as an administrator"; break;
            default: break;
        }
    } else
#endif
    {
        switch (g_last_number) {
            case DZ_IO_NOT_OPEN: why = "the file is not open"; break;
            case DZ_IO_NO_PROGRAM: why = "there is no such program"; break;
            case DZ_IO_SCRIPT: why = "it is a script, which `cmd` runs, given `/c` and its name"; break;
            case DZ_IO_PAGE: why = "a page cannot start another program"; break;
            case 0: why = "the system gave no reason"; break;
            case ENOENT: why = "there is no such file or folder"; break;
            case ENOTDIR: why = "it is not a folder"; break;
            case EISDIR: why = "it is a folder"; break;
            case EACCES:
            case EPERM: why = "permission denied"; break;
            case EROFS: why = "the disk is read-only"; break;
            case EEXIST: why = "it already exists"; break;
#if ENOTEMPTY != EEXIST
            case ENOTEMPTY: why = "the folder is not empty"; break;
#endif
            case EXDEV: why = "the other is on another disk"; break;
            case EBUSY: why = "it is in use"; break;
            case EMFILE:
            case ENFILE: why = "too many files are open"; break;
            case ENOSPC: why = "the disk is full"; break;
            case EPIPE: why = "what was reading it has ended"; break;
            case EFBIG: why = "the file is too big"; break;
            case ENAMETOOLONG: why = "the name is too long"; break;
            case EBADF: why = "the file was not opened for that"; break;
            case EIO: why = "the disk failed"; break;
            case E2BIG: why = "its arguments are too long"; break;
            case ENOEXEC: why = "it is not a program of this system"; break;
            case ENOMEM: why = "there is no memory left"; break;
            default: break;
        }
    }
    if (why == NULL) {
        static _Thread_local char other[48];
        snprintf(other, sizeof other, "the system's error %lu", g_last_number);
        why = other;
    }
    return dz_str_of(why, strlen(why));
}

#if defined(_WIN32)
static bool dz_io_failed_windows(void) {
    g_last_number = GetLastError();
    g_last_windows = true;
    switch (g_last_number) {
        case ERROR_FILE_NOT_FOUND:
        case ERROR_PATH_NOT_FOUND:
        case ERROR_DIRECTORY:  // A file where a folder should be: `ENOTDIR` elsewhere.
        case ERROR_INVALID_DRIVE:
        case ERROR_BAD_NETPATH:
        case ERROR_INVALID_NAME: g_last_error = IO_NOT_FOUND; break;
        case ERROR_ACCESS_DENIED:
        case ERROR_SHARING_VIOLATION:
        case ERROR_LOCK_VIOLATION:
        case ERROR_WRITE_PROTECT: g_last_error = IO_PERMISSION_DENIED; break;
        case ERROR_ALREADY_EXISTS:
        case ERROR_FILE_EXISTS: g_last_error = IO_ALREADY_EXISTS; break;
        default: g_last_error = IO_OTHER; break;
    }
    return false;
}

// Text as Windows wants it: UTF-16 and zero-terminated, `suffix` after it, so a name outside
// ASCII opens. In `small` when it fits, which is nearly always, else allocated (freed by
// `dz_wpath_done`).
static wchar_t* dz_wide(dz_str s, const wchar_t* suffix, wchar_t* small, size_t cap) {
    // A name with a zero in it would be cut there, and `safe.txt\0.png` open `safe.txt`. No name
    // on Windows has a `|`, so this one is not found (T-0867).
    if (s.len > 0 && memchr(s.ptr, 0, s.len) != NULL) { s = dz_str_of("|", 1); }
    const int n = s.len == 0 ? 0
        : MultiByteToWideChar(CP_UTF8, 0, (const char*)s.ptr, (int)s.len, NULL, 0);
    const size_t extra = wcslen(suffix);
    const size_t need = (size_t)n + extra + 1;
    wchar_t* p = need <= cap ? small : (wchar_t*)malloc(need * sizeof(wchar_t));
    if (p == NULL) { small[0] = 0; return small; }
    if (n > 0) { MultiByteToWideChar(CP_UTF8, 0, (const char*)s.ptr, (int)s.len, p, n); }
    memcpy(p + n, suffix, (extra + 1) * sizeof(wchar_t));
    return p;
}

static void dz_wpath_done(wchar_t* p, wchar_t* small) { if (p != small) { free(p); } }

// A path as Windows wants it. One past 247 characters, a folder's most, is given whole and after
// `\\?\`, without which Windows takes no path past 259 unless the machine and the program both say
// otherwise (T-0969). A relative one counts the folder it is from.
static wchar_t* dz_wpath(dz_str s, const wchar_t* suffix, wchar_t* small, size_t cap) {
    wchar_t* p = dz_wide(s, suffix, small, cap);
    const size_t n = wcslen(p);
    if (n == 0) { return p; }
    const bool rooted = p[0] == L'/' || p[0] == L'\\' || (n > 1 && p[1] == L':');
    if (n + (rooted ? 0 : (size_t)GetCurrentDirectoryW(0, NULL)) < 248) { return p; }
    const bool share = (p[0] == L'/' || p[0] == L'\\') && (p[1] == L'/' || p[1] == L'\\');
    // `\\?\` or `\\.\` already, which says how it is to be read.
    if (share && (p[2] == L'?' || p[2] == L'.') && (p[3] == L'/' || p[3] == L'\\')) { return p; }
    const DWORD room = GetFullPathNameW(p, 0, NULL, NULL);
    wchar_t* whole = room == 0 ? NULL : (wchar_t*)malloc(((size_t)room + 8) * sizeof(wchar_t));
    if (whole == NULL) { return p; }
    // A share, `\\server\folder`, is `\\?\UNC\server\folder`: one of its two is written over.
    const size_t at = share ? 6 : 4;
    const DWORD got = GetFullPathNameW(p, room, whole + at, NULL);
    if (got == 0 || got >= room) { free(whole); return p; }
    memcpy(whole, share ? L"\\\\?\\UNC\\" : L"\\\\?\\", (share ? 8 : 4) * sizeof(wchar_t));
    if (p != small) { free(p); }
    return whole;
}

#define DZ_WITH_WPATH(path, suffix, var) wchar_t var##_small[260]; wchar_t* var = dz_wpath(path, suffix, var##_small, sizeof var##_small / sizeof var##_small[0])
#define DZ_WPATH_DONE(var) dz_wpath_done(var, var##_small)

static void dz_seek_end(FILE* f) { (void)_fseeki64(f, 0, SEEK_END); }

size_t dz_native_file_open(dz_str path, uint32_t mode) {
    static const wchar_t* const modes[] = {L"rb", L"wb", L"ab", L"r+b"};
    DZ_WITH_WPATH(path, L"", p);
    // `_wfsopen`, not `_wfopen`, which MSVC's runtime deprecates (a warning in generated code,
    // invariant 7); `_SH_DENYNO` shares the file as `fopen` would.
    FILE* f = mode < 4 ? _wfsopen(p, modes[mode], _SH_DENYNO) : NULL;
    const bool in_use = f == NULL && errno == EACCES && GetLastError() == ERROR_SHARING_VIOLATION;
    // A name Windows allows no file, as `GetLastError`'s ERROR_INVALID_NAME below.
    if (f == NULL && errno == EINVAL) { errno = ENOENT; }
    // A folder is refused as a file no one may open is, and elsewhere as what it is.
    if (f == NULL && errno == EACCES) {
        const DWORD a = GetFileAttributesW(p);
        if (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0) { errno = EISDIR; }
    }
    // `errno` says the same of a file no one may open and of one another program has open.
    if (in_use) {
        SetLastError(ERROR_SHARING_VIOLATION);
        dz_io_failed_windows();
    } else if (f == NULL) {
        dz_io_failed();
    }
    DZ_WPATH_DONE(p);
    if (f == NULL) { return 0; }
    // C says 0 until the first write to a file opened to append, whose end is where it is (T-0980).
    if (mode == 2) { dz_seek_end(f); }
    dz_io_ok();
    return (size_t)(uintptr_t)f;
}

static int dz_seek_to(FILE* f, uint64_t position, int whence) { return _fseeki64(f, (__int64)position, whence); }
#if defined(__TINYC__)
// TCC links Windows' own `msvcrt.dll`, which has no `_ftelli64`; its `fpos_t` is the 64-bit
// position, as MinGW's `ftello64` reads it.
static int64_t dz_tell(FILE* f) {
    fpos_t at;
    return fgetpos(f, &at) == 0 ? (int64_t)at : -1;
}
#else
static int64_t dz_tell(FILE* f) { return (int64_t)_ftelli64(f); }
#endif
#else
// A path zero-terminated: in `small` when it fits, else allocated (freed by `dz_path_done`).
static char* dz_path(dz_str s, char* small, size_t cap) {
    // As `dz_wpath` on Windows: the empty name is nothing's.
    if (s.len > 0 && memchr(s.ptr, 0, s.len) != NULL) { s = dz_str_of("", 0); }
    char* p = s.len + 1 <= cap ? small : (char*)malloc(s.len + 1);
    if (p == NULL) { small[0] = 0; return small; }
    if (s.len > 0) { memcpy(p, s.ptr, s.len); }
    p[s.len] = 0;
    return p;
}

static void dz_path_done(char* p, char* small) { if (p != small) { free(p); } }

#define DZ_WITH_PATH(path, var) char var##_small[512]; char* var = dz_path(path, var##_small, sizeof var##_small)
#define DZ_PATH_DONE(var) dz_path_done(var, var##_small)

static void dz_seek_end(FILE* f) { (void)fseeko(f, 0, SEEK_END); }

size_t dz_native_file_open(dz_str path, uint32_t mode) {
#if defined(__linux__)
    // `e`, closed in a program this one starts (`process.c`).
    static const char* const modes[] = {"rbe", "wbe", "abe", "r+be"};
#else
    static const char* const modes[] = {"rb", "wb", "ab", "r+b"};
#endif
    DZ_WITH_PATH(path, p);
    FILE* f = mode < 4 ? fopen(p, modes[mode]) : NULL;
    // A folder opens for reading here, where on Windows it does not, and then has no bytes to
    // read and a size of no meaning: `read_text` asked for 9 EiB (T-0845).
    struct stat what;
    if (f != NULL && fstat(fileno(f), &what) == 0 && S_ISDIR(what.st_mode)) {
        fclose(f);
        f = NULL;
        errno = EISDIR;
    }
    if (f == NULL) { dz_io_failed(); }
    DZ_PATH_DONE(p);
    if (f == NULL) { return 0; }
    // C says 0 until the first write to a file opened to append, whose end is where it is (T-0980).
    if (mode == 2) { dz_seek_end(f); }
    dz_io_ok();
    return (size_t)(uintptr_t)f;
}

static int dz_seek_to(FILE* f, uint64_t position, int whence) { return fseeko(f, (off_t)position, whence); }
static int64_t dz_tell(FILE* f) { return (int64_t)ftello(f); }
#endif

#if defined(__EMSCRIPTEN__)
// A page has no disk: what the program writes is kept in the browser's IndexedDB and put back
// before the next run's `main` (T-0505). These are `dz`'s own JavaScript (`web_saves.js`),
// which the web link passes as a library; under Node, with no IndexedDB, they do nothing.
extern void dz_web_kept(int fd);
extern void dz_web_removed(const char* path);
extern void dz_web_renamed(const char* from, const char* to);
extern void dz_web_dir_made(const char* path);
#define DZ_WEB_KEPT(f) (fflush(f), dz_web_kept(fileno(f)))
#define DZ_WEB_KEPT_FD(fd) dz_web_kept(fd)
#define DZ_WEB_REMOVED(p, done) ((done) ? dz_web_removed(p) : (void)0)
#define DZ_WEB_RENAMED(p, q, done) ((done) ? dz_web_renamed(p, q) : (void)0)
#define DZ_WEB_DIR_MADE(p, done) ((done) ? dz_web_dir_made(p) : (void)0)
#else
#define DZ_WEB_KEPT(f) ((void)0)
#define DZ_WEB_KEPT_FD(fd) ((void)0)
#define DZ_WEB_REMOVED(p, done) ((void)0)
#define DZ_WEB_RENAMED(p, q, done) ((void)0)
#define DZ_WEB_DIR_MADE(p, done) ((void)0)
#endif

void dz_native_file_close(size_t handle) {
    if (handle != 0) {
        DZ_WEB_KEPT(dz_as_file(handle));
        fclose(dz_as_file(handle));
    }
}

size_t dz_native_file_read(size_t handle, struct sl_u8 buf) {
    if (handle == 0) { dz_io_not_open(); return 0; }
    FILE* f = dz_as_file(handle);
    const size_t n = buf.len == 0 ? 0 : fread(buf.ptr, 1, buf.len, f);
    if (n < buf.len && ferror(f)) {
        dz_io_failed();
        clearerr(f);
    } else {
        dz_io_ok();
    }
    return n;
}

size_t dz_native_file_write(size_t handle, struct sl_u8 data) {
    if (handle == 0) { dz_io_not_open(); return 0; }
    FILE* f = dz_as_file(handle);
    const size_t n = data.len == 0 ? 0 : fwrite(data.ptr, 1, data.len, f);
    if (n < data.len) {
        dz_io_failed();
        clearerr(f);
    } else {
        dz_io_ok();
    }
    return n;
}

bool dz_native_file_seek(size_t handle, uint64_t position) {
    if (handle == 0) { return dz_io_not_open(); }
    return dz_seek_to(dz_as_file(handle), position, SEEK_SET) == 0 ? dz_io_ok() : dz_io_failed();
}

uint64_t dz_native_file_position(size_t handle) {
    if (handle == 0) { dz_io_not_open(); return 0; }
    const int64_t at = dz_tell(dz_as_file(handle));
    if (at < 0) { dz_io_failed(); return 0; }
    dz_io_ok();
    return (uint64_t)at;
}

uint64_t dz_native_file_size(size_t handle) {
    if (handle == 0) { dz_io_not_open(); return 0; }
    FILE* f = dz_as_file(handle);
    const int64_t at = dz_tell(f);
    if (at < 0 || dz_seek_to(f, 0, SEEK_END) != 0) { dz_io_failed(); return 0; }
    const int64_t end = dz_tell(f);
    if (end < 0 || dz_seek_to(f, (uint64_t)at, SEEK_SET) != 0) { dz_io_failed(); return 0; }
    dz_io_ok();
    return (uint64_t)end;
}

bool dz_native_file_flush(size_t handle) {
    if (handle == 0) { return dz_io_not_open(); }
    const bool done = fflush(dz_as_file(handle)) == 0 ? dz_io_ok() : dz_io_failed();
    DZ_WEB_KEPT(dz_as_file(handle));
    return done;
}

#if defined(_WIN32)
bool dz_native_file_remove(dz_str path) {
    DZ_WITH_WPATH(path, L"", p);
    const bool done = DeleteFileW(p) ? dz_io_ok() : dz_io_failed_windows();
    DZ_WPATH_DONE(p);
    return done;
}

// A folder at the new name is never replaced, and no file by a folder: it is said to be there, on every system.
bool dz_native_file_rename(dz_str from, dz_str to) {
    DZ_WITH_WPATH(from, L"", p);
    DZ_WITH_WPATH(to, L"", q);
    const DWORD a = GetFileAttributesW(p);
    const bool folder = a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0;
    bool done = MoveFileExW(p, q, folder ? 0 : MOVEFILE_REPLACE_EXISTING) != 0;
    if (done) {
        dz_io_ok();
    } else {
        dz_io_failed_windows();
        if (g_last_number == ERROR_ACCESS_DENIED && !folder) {
            const DWORD b = GetFileAttributesW(q);
            if (b != INVALID_FILE_ATTRIBUTES && (b & FILE_ATTRIBUTE_DIRECTORY) != 0) {
                errno = EEXIST;
                dz_io_failed();
            }
        }
    }
    DZ_WPATH_DONE(q);
    DZ_WPATH_DONE(p);
    return done;
}

bool dz_native_file_copy(dz_str from, dz_str to) {
    DZ_WITH_WPATH(from, L"", p);
    DZ_WITH_WPATH(to, L"", q);
    const bool done = CopyFileW(p, q, FALSE) != 0;
    if (done) {
        dz_io_ok();
    } else {
        dz_io_failed_windows();
        // A folder is refused as a file no one may open is, and elsewhere as what it is.
        if (g_last_number == ERROR_ACCESS_DENIED) {
            const DWORD a = GetFileAttributesW(p);
            const DWORD b = GetFileAttributesW(q);
            if ((a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0)
                || (b != INVALID_FILE_ATTRIBUTES && (b & FILE_ATTRIBUTE_DIRECTORY) != 0)) {
                errno = EISDIR;
                dz_io_failed();
            }
        }
    }
    DZ_WPATH_DONE(q);
    DZ_WPATH_DONE(p);
    return done;
}

static DWORD dz_attributes(dz_str path) {
    dz_io_ok();
    if (path.len == 0) { return INVALID_FILE_ATTRIBUTES; }
    DZ_WITH_WPATH(path, L"", p);
    const DWORD a = GetFileAttributesW(p);
    DZ_WPATH_DONE(p);
    return a;
}

bool dz_native_path_exists(dz_str path) { return dz_attributes(path) != INVALID_FILE_ATTRIBUTES; }

bool dz_native_path_is_file(dz_str path) {
    const DWORD a = dz_attributes(path);
    return a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) == 0;
}

bool dz_native_path_is_dir(dz_str path) {
    const DWORD a = dz_attributes(path);
    return a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0;
}

bool dz_native_dir_create(dz_str path) {
    DZ_WITH_WPATH(path, L"", p);
    const bool done = CreateDirectoryW(p, NULL) ? dz_io_ok() : dz_io_failed_windows();
    DZ_WPATH_DONE(p);
    return done;
}

bool dz_native_dir_remove(dz_str path) {
    DZ_WITH_WPATH(path, L"", p);
    const bool done = RemoveDirectoryW(p) ? dz_io_ok() : dz_io_failed_windows();
    DZ_WPATH_DONE(p);
    return done;
}

uint64_t dz_native_path_modified_nanos(dz_str path) {
    WIN32_FILE_ATTRIBUTE_DATA data;
    DZ_WITH_WPATH(path, L"", p);
    const BOOL found = GetFileAttributesExW(p, GetFileExInfoStandard, &data);
    DZ_WPATH_DONE(p);
    if (!found) {
        dz_io_failed_windows();
        return 0;
    }
    dz_io_ok();
    // 100-nanosecond ticks since 1601-01-01; the Unix epoch is 11644473600 seconds later.
    const uint64_t ticks = ((uint64_t)data.ftLastWriteTime.dwHighDateTime << 32)
        | data.ftLastWriteTime.dwLowDateTime;
    const uint64_t epoch = 116444736000000000ull;
    return ticks < epoch ? 0 : (ticks - epoch) * 100;
}

typedef struct dz_dir_state {
    HANDLE find;
    WIN32_FIND_DATAW data;
    bool pending;
    char name[MAX_PATH * 4 + 1];
} dz_dir_state;

size_t dz_native_dir_open(dz_str path) {
    dz_dir_state* d = (dz_dir_state*)malloc(sizeof(dz_dir_state));
    if (d == NULL) { g_last_error = IO_OTHER; return 0; }
    DZ_WITH_WPATH(path.len == 0 ? dz_str_of(".", 1) : path, L"/*", p);
    d->find = FindFirstFileW(p, &d->data);
    DZ_WPATH_DONE(p);
    if (d->find == INVALID_HANDLE_VALUE) {
        dz_io_failed_windows();
        free(d);
        return 0;
    }
    d->pending = true;
    dz_io_ok();
    return (size_t)(uintptr_t)d;
}

// The next name in the directory, `.` and `..` aside; it lives until the next call.
struct opt_str dz_native_dir_next(size_t handle) {
    dz_dir_state* d = (dz_dir_state*)(uintptr_t)handle;
    while (d != NULL) {
        if (!d->pending && !FindNextFileW(d->find, &d->data)) { break; }
        d->pending = false;
        const wchar_t* w = d->data.cFileName;
        if (wcscmp(w, L".") == 0 || wcscmp(w, L"..") == 0) { continue; }
        const int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, d->name, (int)sizeof d->name, NULL, NULL);
        if (n <= 1) { continue; }
        return dz_some_str(dz_str_of(d->name, (size_t)(n - 1)));
    }
    return dz_no_str();
}

void dz_native_dir_close(size_t handle) {
    dz_dir_state* d = (dz_dir_state*)(uintptr_t)handle;
    if (d != NULL) {
        FindClose(d->find);
        free(d);
    }
}
#else
bool dz_native_file_remove(dz_str path) {
    DZ_WITH_PATH(path, p);
    const bool done = unlink(p) == 0 ? dz_io_ok() : dz_io_failed();
    DZ_WEB_REMOVED(p, done);
    DZ_PATH_DONE(p);
    return done;
}

// As on Windows, where a folder at the new name is never replaced, nor a file by a folder.
bool dz_native_file_rename(dz_str from, dz_str to) {
    DZ_WITH_PATH(from, p);
    DZ_WITH_PATH(to, q);
    struct stat a, b;
    bool done = false;
    // One folder by two names is one whose name only changes its case, where the disk tells none apart.
    if (lstat(p, &a) == 0 && lstat(q, &b) == 0 && (S_ISDIR(a.st_mode) || S_ISDIR(b.st_mode))
        && !(a.st_dev == b.st_dev && a.st_ino == b.st_ino)) {
        errno = EEXIST;
        dz_io_failed();
    } else {
        done = rename(p, q) == 0 ? dz_io_ok() : dz_io_failed();
    }
    DZ_WEB_RENAMED(p, q, done);
    DZ_PATH_DONE(q);
    DZ_PATH_DONE(p);
    return done;
}

// All of `in` into `out`.
static bool dz_copy_all(int in, int out) {
    char buf[16384];
    for (;;) {
        const ssize_t n = read(in, buf, sizeof buf);
        if (n == 0) { return true; }
        if (n < 0) {
            if (errno == EINTR) { continue; }
            return false;
        }
        for (ssize_t at = 0; at < n;) {
            const ssize_t put = write(out, buf + at, (size_t)(n - at));
            if (put >= 0) { at += put; } else if (errno != EINTR) { return false; }
        }
    }
}

// As `CopyFileW`: who may read and write it is copied too, and one cut short is not left there.
bool dz_native_file_copy(dz_str from, dz_str to) {
    DZ_WITH_PATH(from, p);
    DZ_WITH_PATH(to, q);
    struct stat a, b;
    bool done = false, same = false;
    int out = -1;
    const int in = open(p, O_RDONLY | O_CLOEXEC);
    if (in >= 0 && fstat(in, &a) == 0) {
        if (S_ISDIR(a.st_mode)) {
            errno = EISDIR;
        } else {
            // Not emptied before it is known to be another file: `in` would be too.
            out = open(q, O_WRONLY | O_CREAT | O_CLOEXEC, a.st_mode & 0777);
        }
    }
    if (out >= 0 && fstat(out, &b) == 0) {
        same = a.st_dev == b.st_dev && a.st_ino == b.st_ino;
        const bool plain = S_ISREG(b.st_mode);
        if (same) {
            errno = EBUSY;
        } else {
            done = (!plain || ftruncate(out, 0) == 0) && dz_copy_all(in, out);
            if (done && plain) { (void)!fchmod(out, a.st_mode & 0777); }
            if (!done && plain) {
                const int why = errno;
                unlink(q);
                errno = why;
            }
        }
    }
    if (done) { DZ_WEB_KEPT_FD(out); }
    int why = errno;
    if (out >= 0 && close(out) != 0 && done) { done = false; why = errno; }
    if (in >= 0) { close(in); }
    errno = why;
    if (done) { dz_io_ok(); } else { dz_io_failed(); }
    if (same) { g_last_error = IO_PERMISSION_DENIED; }
    DZ_PATH_DONE(q);
    DZ_PATH_DONE(p);
    return done;
}

static bool dz_stat_path(dz_str path, struct stat* st) {
    dz_io_ok();
    if (path.len == 0) {
        errno = ENOENT;
        return false;
    }
    DZ_WITH_PATH(path, p);
    const bool found = stat(p, st) == 0;
    DZ_PATH_DONE(p);
    return found;
}

bool dz_native_path_exists(dz_str path) {
    struct stat st;
    return dz_stat_path(path, &st);
}

bool dz_native_path_is_file(dz_str path) {
    struct stat st;
    return dz_stat_path(path, &st) && S_ISREG(st.st_mode);
}

bool dz_native_path_is_dir(dz_str path) {
    struct stat st;
    return dz_stat_path(path, &st) && S_ISDIR(st.st_mode);
}

bool dz_native_dir_create(dz_str path) {
    DZ_WITH_PATH(path, p);
    const bool done = mkdir(p, 0777) == 0 ? dz_io_ok() : dz_io_failed();
    DZ_WEB_DIR_MADE(p, done);
    DZ_PATH_DONE(p);
    return done;
}

bool dz_native_dir_remove(dz_str path) {
    DZ_WITH_PATH(path, p);
    const bool done = rmdir(p) == 0 ? dz_io_ok() : dz_io_failed();
    DZ_WEB_REMOVED(p, done);
    DZ_PATH_DONE(p);
    return done;
}

uint64_t dz_native_path_modified_nanos(dz_str path) {
    struct stat st;
    if (!dz_stat_path(path, &st)) {
        dz_io_failed();
        return 0;
    }
    dz_io_ok();
#if defined(__APPLE__)
    const long nanos = st.st_mtimespec.tv_nsec;
#else
    const long nanos = st.st_mtim.tv_nsec;
#endif
    const int64_t secs = (int64_t)st.st_mtime;
    return secs < 0 ? 0 : (uint64_t)secs * 1000000000ull + (uint64_t)nanos;
}

size_t dz_native_dir_open(dz_str path) {
    DZ_WITH_PATH(path.len == 0 ? dz_str_of(".", 1) : path, p);
    DIR* d = opendir(p);
    if (d == NULL) { dz_io_failed(); }
    DZ_PATH_DONE(p);
    if (d == NULL) { return 0; }
    dz_io_ok();
    return (size_t)(uintptr_t)d;
}

// The next name in the directory, `.` and `..` aside; it lives until the next call.
struct opt_str dz_native_dir_next(size_t handle) {
    DIR* d = (DIR*)(uintptr_t)handle;
    while (d != NULL) {
        struct dirent* e = readdir(d);
        if (e == NULL) { break; }
        if (strcmp(e->d_name, ".") == 0 || strcmp(e->d_name, "..") == 0) { continue; }
        return dz_some_str(dz_str_of(e->d_name, strlen(e->d_name)));
    }
    return dz_no_str();
}

void dz_native_dir_close(size_t handle) {
    if (handle != 0) { closedir((DIR*)(uintptr_t)handle); }
}
#endif

// Clinger's fast path ("How to Read Floating Point Numbers Accurately", 1990): a decimal of
// at most 19 digits whose value is below 2^53, scaled by at most 10^22, is that integer
// times or divided by an exact power of ten, which the one IEEE operation rounds correctly,
// as `strtod` does. Most numbers a program reads are such (`json`'s); the rest, and anything
// that is not `[+-]digits[.digits][(e|E)[+-]digits]`, go to `strtod`. `false` for those.
static bool dz_parse_f64_fast(const uint8_t* p, size_t len, double* out) {
    static const double pow10[23] = {1e0,  1e1,  1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                     1e8,  1e9,  1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
                                     1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22};
    size_t i = 0;
    bool negative = false;
    if (i < len && (p[i] == '+' || p[i] == '-')) { negative = p[i++] == '-'; }
    uint64_t m = 0;
    int digits = 0, scale = 0;
    bool any = false;
    for (; i < len && p[i] >= '0' && p[i] <= '9'; ++i) {
        any = true;
        if (m == 0 && p[i] == '0') { continue; }
        if (++digits > 19) { return false; }
        m = m * 10 + (uint64_t)(p[i] - '0');
    }
    if (i < len && p[i] == '.') {
        for (++i; i < len && p[i] >= '0' && p[i] <= '9'; ++i) {
            any = true;
            --scale;
            if (m == 0 && p[i] == '0') { continue; }
            if (++digits > 19) { return false; }
            m = m * 10 + (uint64_t)(p[i] - '0');
        }
    }
    if (!any) { return false; }
    if (i < len && (p[i] == 'e' || p[i] == 'E')) {
        ++i;
        bool down = false;
        if (i < len && (p[i] == '+' || p[i] == '-')) { down = p[i++] == '-'; }
        if (i == len) { return false; }
        int e = 0;
        for (; i < len && p[i] >= '0' && p[i] <= '9'; ++i) {
            if (e > 1000) { return false; }
            e = e * 10 + (p[i] - '0');
        }
        scale += down ? -e : e;
    }
    if (i != len || m > (1ull << 53) || scale < -22 || scale > 22) { return false; }
    double v = (double)m;
    v = scale < 0 ? v / pow10[-scale] : v * pow10[scale];
    *out = negative ? -v : v;
    return true;
}

// Where the first digit of a decimal that is not zero is, and the power of ten it counts;
// `false` for a zero.
static bool dz_decimal_top(const uint8_t* p, size_t len, size_t* first, long* power) {
    size_t digits = 0, before = 0;
    bool found = false, point = false;
    size_t i = 0;
    long top = 0;
    for (; i < len && p[i] != 'e' && p[i] != 'E'; ++i) {
        if (p[i] == '.') { point = true; before = digits; continue; }
        if (p[i] < '0' || p[i] > '9') { continue; }  // The sign.
        if (!found && p[i] != '0') { found = true; *first = i; top = (long)digits; }
        ++digits;
    }
    if (!point) { before = digits; }
    long e = 0;
    if (i < len) {
        const bool down = p[++i] == '-';
        if (down || p[i] == '+') { ++i; }
        for (; i < len; ++i) {
            if (e < 100000000) { e = e * 10 + (p[i] - '0'); }
        }
        if (down) { e = -e; }
    }
    *power = (long)before - 1 - top + e;
    return found;
}

// The magnitudes of two decimals compared, digit by digit: -1, 0 or 1.
static int dz_decimal_compare(const uint8_t* a, size_t an, const uint8_t* b, size_t bn) {
    size_t i = 0, j = 0;
    long pa = 0, pb = 0;
    const bool some_a = dz_decimal_top(a, an, &i, &pa), some_b = dz_decimal_top(b, bn, &j, &pb);
    if (!some_a || !some_b) { return (int)some_a - (int)some_b; }
    if (pa != pb) { return pa < pb ? -1 : 1; }
    for (;;) {
        if (i < an && a[i] == '.') { ++i; }
        if (j < bn && b[j] == '.') { ++j; }
        const bool more_a = i < an && a[i] >= '0' && a[i] <= '9';
        const bool more_b = j < bn && b[j] >= '0' && b[j] <= '9';
        if (!more_a && !more_b) { return 0; }
        const uint8_t x = more_a ? a[i++] : '0', y = more_b ? b[j++] : '0';
        if (x != y) { return x < y ? -1 : 1; }
    }
}

#ifdef DZ_STRTOD_MISSES
// Whether `strtod` may not give the nearest double to this decimal. `msvcrt.dll`'s, which TCC links,
// reads 17 digits and drops the rest; the Universal CRT rounds some exact middles to the odd double,
// all of them 22 digits or longer (T-0978); musl misses what is just past one of 750 (T-1265).
static bool dz_strtod_may_miss(const uint8_t* p, size_t len) {
#if defined(__TINYC__)
    (void)p;
    return len != 0;
#else
    size_t digits = 0;
    for (size_t i = 0; i < len && p[i] != 'e' && p[i] != 'E'; ++i) {
        if (p[i] >= '0' && p[i] <= '9' && (digits != 0 || p[i] != '0')) { ++digits; }
    }
    return digits > 19;
#endif
}

// Whether the nearest double to a decimal is this one, by its bits, or one below it: whether the
// text is under the exact middle between this and the next, or just there and this one even.
static bool dz_nearest_at_most(const uint8_t* p, size_t len, uint64_t bits) {
    char middle[1500];
    double v;
    if (bits >= 0x7ff0000000000000ull) { return true; }
    memcpy(&v, &bits, sizeof v);
    uint64_t m;
    int e;
    dz_double_parts(v, &m, &e);
    const size_t n = dz_exact_parts(false, 2 * m + 1, e - 1, e < 1 ? 1 - e : 0, middle, sizeof middle);
    const int side = dz_decimal_compare(p, len, (const uint8_t*)middle, n);
    return side < 0 || (side == 0 && (bits & 1) == 0);
}

// The nearest double to a decimal, from one beside it, as a rule: MinGW's `strtod` gives 2^-1022 for
// some decimals a few steps above 0, and then every double is asked, half of those left at a time
// (T-1265).
static double dz_nearest_double(const uint8_t* p, size_t len, double beside) {
    uint64_t at, low = 0, high = 0x7ff0000000000000ull;
    memcpy(&at, &beside, sizeof at);
    at &= UINT64_MAX >> 1;
    for (int tries = 0; tries < 4 && low < high; ++tries) {
        if (!dz_nearest_at_most(p, len, at)) {
            low = ++at;
        } else if (at > low && dz_nearest_at_most(p, len, at - 1)) {
            high = --at;
        } else {
            low = high = at;
        }
    }
    while (low < high) {
        const uint64_t mid = low + (high - low) / 2;
        if (dz_nearest_at_most(p, len, mid)) { high = mid; } else { low = mid + 1; }
    }
    double v;
    memcpy(&v, &low, sizeof v);
    // The text's sign, which `msvcrt.dll` loses with a number too small for a double (T-0978).
    return p[0] == '-' ? -v : v;
}
#endif

struct opt_f64 dz_native_text_parse_quick(dz_str text) {
    struct opt_f64 o;
    memset(&o, 0, sizeof o);
    o.has = dz_parse_f64_fast(text.ptr, text.len, &o.value);
    return o;
}

// `strtod` on the whole text, which must all be taken. Past what an `f64` holds is `none`
// (spec §14.4), where `strtod` says infinity.
struct opt_f64 dz_native_text_parse_f64(dz_str text) {
    struct opt_f64 o;
    memset(&o, 0, sizeof o);
    if (dz_parse_f64_fast(text.ptr, text.len, &o.value)) {
        o.has = true;
        return o;
    }
    // `strtod` reads the point of C's locale, which is what it writes between these two digits.
    char point[16];
    const int written = snprintf(point, sizeof point, "%.1f", 1.5);
    const size_t point_len = written > 2 && written < 16 ? (size_t)written - 2 : 1;
    char small[128];
    const size_t cap = text.len + point_len + 1;
    char* buf = cap <= sizeof small ? small : (char*)malloc(cap);
    if (buf == NULL) { return o; }
    size_t n = 0;
    for (size_t i = 0; i < text.len; ++i) {
        if (text.ptr[i] == '.' && n + point_len + (text.len - i) <= cap) {
            memcpy(buf + n, point + 1, point_len);
            n += point_len;
        } else {
            buf[n++] = (char)text.ptr[i];
        }
    }
    buf[n] = 0;
    char* end = NULL;
    double v = strtod(buf, &end);
#ifdef DZ_STRTOD_MISSES
    if (end == buf + n && dz_strtod_may_miss(text.ptr, text.len)) {
        v = dz_nearest_double(text.ptr, text.len, v);
    }
#endif
    o.has = end == buf + n && !isinf(v);
    o.value = o.has ? v : 0.0;
    if (buf != small) { free(buf); }
    return o;
}

static double dz_f32_wide(float f) { return isinf(f) ? (f < 0 ? -0x1p128 : 0x1p128) : (double)f; }

// The nearest `f32`. The nearest `f64` rounded again is that one, unless the `f64` is exactly
// halfway between two `f32`s: which side the text was on is lost, and it is asked of the text.
// Not `strtof`, which rounds twice itself where TCC links `msvcrt.dll` (`tools/tcc`).
struct opt_f32 dz_native_text_parse_f32(dz_str text) {
    struct opt_f32 o;
    memset(&o, 0, sizeof o);
    const struct opt_f64 wide = dz_native_text_parse_f64(text);
    if (!wide.has) { return o; }
    const double v = wide.value;
    float f = (float)v;
    // Exactly halfway is one bit, the first an `f32` has no room for, and none after it; only an
    // `f32` below 2^-126 has room for fewer. `nextafterf` was most of what this took (T-1464).
    uint64_t bits;
    memcpy(&bits, &v, sizeof bits);
    if ((bits & 0x1fffffff) == 0x10000000 || (fabs(v) < 0x1p-126 && dz_f32_wide(f) != v)) {
        const float g = nextafterf(f, v > dz_f32_wide(f) ? INFINITY : -INFINITY);
        if ((dz_f32_wide(f) + dz_f32_wide(g)) / 2 == v) {
            uint8_t exact[256];
            const struct sl_u8 out = {exact, sizeof exact};
            // An `f32`'s halves have 150 digits after the point at most.
            const size_t n = dz_native_format_float(v, 160, false, out);
            const int side = dz_decimal_compare(text.ptr, text.len, exact, n);
            const bool f_is_less = fabs(dz_f32_wide(f)) < fabs(dz_f32_wide(g));
            if (side != 0 && (side < 0) != f_is_less) { f = g; }
        }
    }
    o.has = !isinf(f);
    o.value = o.has ? f : 0.0f;
    return o;
}

#if defined(_WIN32)
// In UTF-16, as the C++ runtime reads it, and as UTF-8, in memory that is the caller's to free
// (`dz_native_process_env_done`): one kept here for the next call to free was freed while
// another thread read it (T-0836).
struct opt_str dz_native_process_env(dz_str name) {
    wchar_t wname_small[260];
    wchar_t* wname = dz_wide(name, L"", wname_small, sizeof wname_small / sizeof wname_small[0]);
    const DWORD size = GetEnvironmentVariableW(wname, NULL, 0);
    wchar_t* value = size == 0 ? NULL : (wchar_t*)malloc(size * sizeof(wchar_t));
    if (value != NULL) { GetEnvironmentVariableW(wname, value, size); }
    DZ_WPATH_DONE(wname);
    if (value == NULL) { return dz_no_str(); }
    const int bytes = WideCharToMultiByte(CP_UTF8, 0, value, -1, NULL, 0, NULL, NULL);
    char* text = bytes > 0 ? (char*)malloc((size_t)bytes) : NULL;
    if (text != NULL) { WideCharToMultiByte(CP_UTF8, 0, value, -1, text, bytes, NULL, NULL); }
    free(value);
    return text == NULL ? dz_no_str() : dz_some_str(dz_str_of(text, (size_t)(bytes - 1)));
}

// Set, unless it is set already. By C's own call where there is a value, which tells the system too, so a C
// library's `getenv` finds it; that one takes an empty value for none.
bool dz_native_process_set_env(dz_str name, dz_str value) {
    wchar_t wname_small[260];
    wchar_t* wname = dz_wide(name, L"=", wname_small, sizeof wname_small / sizeof wname_small[0]);
    wchar_t wvalue_small[260];
    wchar_t* wvalue = dz_wide(value, L"", wvalue_small, sizeof wvalue_small / sizeof wvalue_small[0]);
    const size_t n = wcslen(wname);
    const size_t m = wcslen(wvalue);
    dz_io_ok();
    bool set = true;
    if (n > 0) { wname[n - 1] = 0; }
    if (GetEnvironmentVariableW(wname, NULL, 0) == 0) {
        wchar_t* both = m == 0 ? NULL : (wchar_t*)malloc((n + m + 1) * sizeof(wchar_t));
        if (both != NULL) {
            memcpy(both, wname, n * sizeof(wchar_t));
            both[n - 1] = L'=';
            memcpy(both + n, wvalue, (m + 1) * sizeof(wchar_t));
            (void)_wputenv(both);
            free(both);
        }
        set = SetEnvironmentVariableW(wname, wvalue) != 0;
        if (!set) { dz_io_failed_windows(); }
    }
    DZ_WPATH_DONE(wname);
    DZ_WPATH_DONE(wvalue);
    return set;
}
#else
// Held where the environment is read or changed, and where a program is given it (`process.c`): a
// `getenv`'s text is the environment's own, which `setenv` may free.
static pthread_mutex_t dz_env_lock = PTHREAD_MUTEX_INITIALIZER;

struct opt_str dz_native_process_env(dz_str name) {
    DZ_WITH_PATH(name, n);
    pthread_mutex_lock(&dz_env_lock);
    const char* value = getenv(n);
    const size_t len = value == NULL ? 0 : strlen(value);
    char* text = value == NULL ? NULL : (char*)malloc(len + 1);
    if (text != NULL) { memcpy(text, value, len + 1); }
    pthread_mutex_unlock(&dz_env_lock);
    DZ_PATH_DONE(n);
    return text == NULL ? dz_no_str() : dz_some_str(dz_str_of(text, len));
}

// Set, unless it is set already.
bool dz_native_process_set_env(dz_str name, dz_str value) {
    DZ_WITH_PATH(name, n);
    DZ_WITH_PATH(value, v);
    dz_io_ok();
    pthread_mutex_lock(&dz_env_lock);
    const bool set = setenv(n, v, 0) == 0;
    if (!set) { dz_io_failed(); }
    pthread_mutex_unlock(&dz_env_lock);
    DZ_PATH_DONE(n);
    DZ_PATH_DONE(v);
    return set;
}
#endif
void dz_native_process_env_done(dz_str value) { free((void*)(uintptr_t)value.ptr); }

// --- what is printed ------------------------------------------------------------------

void dz_native_output_flush(void) { fflush(stdout); }

// Bytes as they are, to the system itself: a text stream on Windows writes `\n` as two bytes. What
// `print!` holds goes before them.
bool dz_native_output_write(struct sl_u8 bytes) {
    dz_io_ok();
    if (fflush(stdout) != 0) {
        dz_io_failed();
        clearerr(stdout);
        return false;
    }
    const uint8_t* at = bytes.ptr;
    size_t left = bytes.len;
#if defined(_WIN32)
    HANDLE h = GetStdHandle(STD_OUTPUT_HANDLE);
    // A program with no console and nowhere sent, as a window's: what it prints goes nowhere.
    if (h == NULL || h == INVALID_HANDLE_VALUE) { return true; }
    while (left > 0) {
        // A console takes no more than this at once on older systems.
        const DWORD some = left > 32768 ? 32768 : (DWORD)left;
        DWORD put = 0;
        if (!WriteFile(h, at, some, &put, NULL)) { return dz_io_failed_windows(); }
        at += put;
        left -= put;
    }
#else
    while (left > 0) {
        const ssize_t put = write(STDOUT_FILENO, at, left);
        if (put < 0) {
            if (errno == EINTR) { continue; }
            return dz_io_failed();
        }
        at += put;
        left -= (size_t)put;
    }
#endif
    return true;
}

// --- what is typed, or piped in (spec §14.4, T-0891) ----------------------------------
//
// Read from the system itself, a piece at a time: `fread` would wait until a whole buffer is
// there, where a line that was typed is to be had at once. A Windows console is read in
// UTF-16, as it is written: its bytes are in whatever old code page it has.

static uint8_t dz_in_bytes[4096];
static size_t dz_in_at = 0;
static size_t dz_in_len = 0;
static bool dz_in_ended = false;

#if defined(_WIN32)
static SRWLOCK dz_in_lock = SRWLOCK_INIT;
void dz_native_input_hold(void) { AcquireSRWLockExclusive(&dz_in_lock); }
void dz_native_input_let_go(void) { ReleaseSRWLockExclusive(&dz_in_lock); }

static bool dz_in_fill(void) {
    HANDLE h = GetStdHandle(STD_INPUT_HANDLE);
    DWORD got = 0;
    // A program with no console and nothing piped in, as a window's, has nothing to read.
    if (h == NULL || h == INVALID_HANDLE_VALUE) { return true; }
    DWORD mode = 0;
    if (GetConsoleMode(h, &mode)) {
        // Half of a character that takes two, where a long line was cut between them.
        static wchar_t half = 0;
        wchar_t wide[1024];
        DWORD n = 0;
        if (half != 0) { wide[n++] = half; half = 0; }
        DWORD more = 0;
        if (!ReadConsoleW(h, wide + n, 1000, &more, NULL)) {
            return dz_io_failed_windows();
        }
        // Ctrl+Z at the start of a line is the end, as C has it.
        if (more == 0 || wide[n] == 0x1A) { return true; }
        n += more;
        if (wide[n - 1] >= 0xD800 && wide[n - 1] < 0xDC00) { half = wide[--n]; }
        if (n > 0) {
            dz_in_len = (size_t)WideCharToMultiByte(CP_UTF8, 0, wide, (int)n, (char*)dz_in_bytes,
                (int)sizeof dz_in_bytes, NULL, NULL);
        }
        return true;
    }
    if (!ReadFile(h, dz_in_bytes, (DWORD)sizeof dz_in_bytes, &got, NULL)) {
        // What wrote to the pipe has ended.
        if (GetLastError() == ERROR_BROKEN_PIPE) { return true; }
        return dz_io_failed_windows();
    }
    dz_in_len = got;
    return true;
}
#else
static pthread_mutex_t dz_in_lock = PTHREAD_MUTEX_INITIALIZER;
void dz_native_input_hold(void) { pthread_mutex_lock(&dz_in_lock); }
void dz_native_input_let_go(void) { pthread_mutex_unlock(&dz_in_lock); }

static bool dz_in_fill(void) {
    for (;;) {
        const ssize_t n = read(STDIN_FILENO, dz_in_bytes, sizeof dz_in_bytes);
        if (n >= 0) {
            dz_in_len = (size_t)n;
            return true;
        }
        // A program started with no input at all has none to read.
        if (errno == EBADF) { return true; }
        if (errno != EINTR) { return dz_io_failed(); }
    }
}
#endif

// What there is next, up to the end of a line if `line`: 0 at the end, and where it could not be read.
size_t dz_native_input_read(struct sl_u8 buf, bool line) {
    dz_io_ok();
    if (dz_in_at == dz_in_len && !dz_in_ended && buf.len > 0) {
        dz_in_at = 0;
        dz_in_len = 0;
        if (!dz_in_fill()) { return 0; }
        dz_in_ended = dz_in_len == 0;
    }
    size_t n = dz_in_len - dz_in_at;
    if (n > buf.len) { n = buf.len; }
    if (n == 0) { return 0; }
    if (line) {
        const uint8_t* end = (const uint8_t*)memchr(dz_in_bytes + dz_in_at, '\n', n);
        if (end != NULL) { n = (size_t)(end - (dz_in_bytes + dz_in_at)) + 1; }
    }
    memcpy(buf.ptr, dz_in_bytes + dz_in_at, n);
    dz_in_at += n;
    return n;
}

// How a program ends beside threads that run on (T-1513).
//
// Microsoft's C library, linked into the program, takes its streams down and only then ends the
// process: a thread that printed in between was given a lock no longer there, and the program crashed
// where it should have ended with a code. So the process is ended by the last thing `exit` runs,
// before that. It is the last for being registered first, ahead of the constructors of C++, whose
// destructors then run as they should. The other C libraries end the process first, or keep the locks.
#if defined(_MSC_VER)
static atomic_bool dz_ends_by_itself;
static int32_t dz_end_code;
static void __cdecl dz_end_process(void) {
    if (!atomic_load(&dz_ends_by_itself)) { return; }
    fflush(NULL);
    ExitProcess((UINT)dz_end_code);
}
static void __cdecl dz_end_register(void) { atexit(&dz_end_process); }
#pragma section(".CRT$XCB", long, read)
extern void(__cdecl* const dz_end_registered)(void);
__declspec(allocate(".CRT$XCB")) void(__cdecl* const dz_end_registered)(void) = dz_end_register;
#pragma comment(linker, "/include:dz_end_registered")
#endif

// One thread ends the program, the first to come here, and another that comes meanwhile waits for
// the end: C leaves undefined what `exit` called twice does. One already ending it goes on, as a
// `drop` that `exit` runs may ask for it again. Not on the web, where a thread's `exit` is the
// page's to carry out, once the page's own thread lets it, so that thread must not wait for it.
void dz_end_first(int32_t code) {
#if !defined(__EMSCRIPTEN__)
    static atomic_int ending;
    static _Thread_local bool mine;
    if (!mine && atomic_exchange(&ending, 1) != 0) {
        for (;;) { dz_native_sleep_nanos(1000000000); }
    }
    mine = true;
#endif
#if defined(_WIN32)
    // Where another thread is ending just now, Windows may end the process before the C library has
    // written out what was printed: with its code, and none of its text (T-1607).
    fflush(stdout);
#endif
#if defined(_MSC_VER)
    dz_end_code = code;
    atomic_store(&dz_ends_by_itself, true);
#else
    (void)code;
#endif
}

void dz_native_process_exit(int32_t code) {
    dz_end_first(code);
    fflush(NULL);
    exit(code);
}

// `TrackingAllocator`'s one lock (spec §14.7), as the C++ shim's.
#if defined(_WIN32)
static SRWLOCK dz_memory_tracker_mutex = SRWLOCK_INIT;

void dz_native_memory_tracker_lock(void) {
    if (dz_panic_may_hold()) {
        const uint64_t since = dz_native_monotonic_nanos();
        while (!TryAcquireSRWLockExclusive(&dz_memory_tracker_mutex)) { dz_panic_try_again(since); }
        return;
    }
    AcquireSRWLockExclusive(&dz_memory_tracker_mutex);
}
void dz_native_memory_tracker_unlock(void) { ReleaseSRWLockExclusive(&dz_memory_tracker_mutex); }
#else
static pthread_mutex_t dz_memory_tracker_mutex = PTHREAD_MUTEX_INITIALIZER;

void dz_native_memory_tracker_lock(void) {
    if (dz_panic_may_hold()) {
        const uint64_t since = dz_native_monotonic_nanos();
        while (pthread_mutex_trylock(&dz_memory_tracker_mutex) != 0) { dz_panic_try_again(since); }
        return;
    }
    if (pthread_mutex_lock(&dz_memory_tracker_mutex) != 0) { abort(); }
}

void dz_native_memory_tracker_unlock(void) {
    if (pthread_mutex_unlock(&dz_memory_tracker_mutex) != 0) { abort(); }
}
#endif

// The atomic counts of an `Rc` or `Weak` whose value code running at the same time may reach
// (spec §14.5, §22.4); `std` counts every other with plain integers itself. The release
// orders what this thread did with the value before the count reaching zero, and the drop
// after.
#define DZ_COUNT(p) ((_Atomic size_t*)(size_t*)(p))
void dz_native_rc_count_add(size_t* count) {
    atomic_fetch_add_explicit(DZ_COUNT(count), 1, memory_order_relaxed);
}
bool dz_native_rc_count_release(size_t* count) {
    return atomic_fetch_sub_explicit(DZ_COUNT(count), 1, memory_order_acq_rel) == 1;
}
size_t dz_native_rc_count_load(const size_t* count) {
    return atomic_load_explicit(DZ_COUNT(count), memory_order_acquire);
}
bool dz_native_rc_count_add_unless_zero(size_t* count) {
    size_t n = atomic_load_explicit(DZ_COUNT(count), memory_order_relaxed);
    while (n != 0) {
        if (atomic_compare_exchange_weak_explicit(DZ_COUNT(count), &n, n + 1,
                                                  memory_order_acquire, memory_order_relaxed)) {
            return true;
        }
    }
    return false;
}

