// --- another program, started and waited for (spec §14.4, T-0891) -----------------------
//
// `words` is the program and its arguments, each ended by a zero byte, which none of them can hold:
// that is how every system is given them. The program is looked for in `PATH`'s folders alone, where
// its name has no folder of its own, and no shell reads anything. A failure is a file's:
// `io_last_error` and `io_last_reason`.

static size_t dz_no_process(uint32_t error, unsigned long why) {
    g_last_error = error;
    dz_io_number(why);
    return 0;
}

#if !defined(__EMSCRIPTEN__)
// The word after this one, and NULL after the last.
static const char* dz_word_after(const char* word, struct sl_u8 words) {
    word += strlen(word) + 1;
    return word < (const char*)words.ptr + words.len ? word : NULL;
}
#endif

#if defined(_WIN32)
typedef struct dz_child {
    HANDLE process;
    HANDLE printed;  // Where what it prints is read from; NULL where it is not.
} dz_child;

// `STARTUPINFOEXW` and its calls by hand: another's TCC has headers without them (T-0720).
struct _PROC_THREAD_ATTRIBUTE_LIST;
typedef struct dz_startup {
    STARTUPINFOW info;
    struct _PROC_THREAD_ATTRIBUTE_LIST* given;
} dz_startup;
#if defined(__TINYC__)
__declspec(dllimport) BOOL WINAPI InitializeProcThreadAttributeList(struct _PROC_THREAD_ATTRIBUTE_LIST*, DWORD, DWORD, PSIZE_T);
__declspec(dllimport) BOOL WINAPI UpdateProcThreadAttribute(struct _PROC_THREAD_ATTRIBUTE_LIST*, DWORD, DWORD_PTR, PVOID, SIZE_T, PVOID, PSIZE_T);
__declspec(dllimport) void WINAPI DeleteProcThreadAttributeList(struct _PROC_THREAD_ATTRIBUTE_LIST*);
#endif
#define DZ_ONLY_THESE_HANDLES 0x00020002u      // PROC_THREAD_ATTRIBUTE_HANDLE_LIST
#define DZ_HAS_ATTRIBUTES 0x00080000u          // EXTENDED_STARTUPINFO_PRESENT

static bool dz_ends_in(const wchar_t* s, const wchar_t* end) {
    const size_t n = wcslen(s), m = wcslen(end);
    return n > m && _wcsicmp(s + n - m, end) == 0;
}

// The file of a program called `name` in the folder that is `folder`'s first `n` characters: whole, and
// the caller's to free. NULL where there is none. `git` is `git.exe`, and `npm` may be `npm.cmd`, which is
// found to say so; a file called just that is none that Windows starts, unless its folder is given.
static wchar_t* dz_program_in(const wchar_t* folder, size_t n, const wchar_t* name) {
    const size_t len = wcslen(name);
    wchar_t* p = (wchar_t*)malloc((n + len + 6) * sizeof(wchar_t));
    if (p == NULL) { return NULL; }
    if (n > 0) {
        memcpy(p, folder, n * sizeof(wchar_t));
        if (p[n - 1] != L'\\' && p[n - 1] != L'/') { p[n++] = L'\\'; }
    }
    memcpy(p + n, name, (len + 1) * sizeof(wchar_t));
    wchar_t* whole = NULL;
    static const wchar_t* const ends[] = {L".exe", L"", L".cmd", L".bat"};
    const bool as_named = n == 0 || wcschr(name, L'.') != NULL;
    for (int i = dz_ends_in(name, L".exe") ? 1 : 0; i < 4 && whole == NULL; ++i) {
        if (i == 1 && !as_named) { continue; }
        memcpy(p + n + len, ends[i], (wcslen(ends[i]) + 1) * sizeof(wchar_t));
        const DWORD a = GetFileAttributesW(p);
        if (a == INVALID_FILE_ATTRIBUTES || (a & FILE_ATTRIBUTE_DIRECTORY) != 0) { continue; }
        const DWORD room = GetFullPathNameW(p, 0, NULL, NULL);
        whole = (wchar_t*)malloc(((size_t)room + 1) * sizeof(wchar_t));
        if (whole != NULL && GetFullPathNameW(p, room + 1, whole, NULL) == 0) {
            free(whole);
            whole = NULL;
        }
    }
    free(p);
    return whole;
}

// The file of the program called `name`. The folder the program is in, and the one it runs in, are not
// looked in as `CreateProcessW` would: a file left there is not started for one of the system's.
static wchar_t* dz_find_program(const wchar_t* name) {
    if (name[0] == 0) { return NULL; }
    if (wcspbrk(name, L"/\\:") != NULL) { return dz_program_in(L"", 0, name); }
    const DWORD size = GetEnvironmentVariableW(L"PATH", NULL, 0);
    wchar_t* path = size == 0 ? NULL : (wchar_t*)malloc(size * sizeof(wchar_t));
    wchar_t* found = NULL;
    if (path != NULL && GetEnvironmentVariableW(L"PATH", path, size) != 0) {
        for (const wchar_t* at = path; *at != 0 && found == NULL;) {
            size_t n = wcscspn(at, L";");
            const wchar_t* next = at + n + (at[n] != 0 ? 1 : 0);
            if (n > 1 && at[0] == L'"' && at[n - 1] == L'"') { ++at; n -= 2; }
            if (n > 0) { found = dz_program_in(at, n, name); }
            at = next;
        }
    }
    free(path);
    return found;
}

// `word` at `out` as a Windows program's start splits its line again: between quotes where it has to be,
// a quote in it after a `\`, and each `\` before a quote twice. The length, two more than twice the word's at most.
static size_t dz_quoted_word(wchar_t* out, const wchar_t* word) {
    size_t n = 0, slashes = 0;
    if (word[0] != 0 && wcspbrk(word, L" \t\n\v\"") == NULL) {
        n = wcslen(word);
        memcpy(out, word, n * sizeof(wchar_t));
        return n;
    }
    out[n++] = L'"';
    for (; *word != 0; ++word) {
        if (*word == L'\\') {
            ++slashes;
        } else {
            if (*word == L'"') {
                for (size_t i = 0; i <= slashes; ++i) { out[n++] = L'\\'; }
            }
            slashes = 0;
        }
        out[n++] = *word;
    }
    for (; slashes > 0; --slashes) { out[n++] = L'\\'; }
    out[n++] = L'"';
    return n;
}

// The line of all the words, each with a space before it but the first. A word of `n` bytes has `n`
// characters at most.
static wchar_t* dz_command_line(struct sl_u8 words) {
    size_t count = 0;
    for (const char* w = (const char*)words.ptr; w != NULL; w = dz_word_after(w, words)) { ++count; }
    wchar_t* line = (wchar_t*)malloc((words.len * 2 + count * 3 + 1) * sizeof(wchar_t));
    if (line == NULL) { return NULL; }
    size_t n = 0;
    for (const char* w = (const char*)words.ptr; w != NULL; w = dz_word_after(w, words)) {
        wchar_t small[260];
        wchar_t* word = dz_wide(dz_str_of(w, strlen(w)), L"", small, sizeof small / sizeof small[0]);
        if (n > 0) { line[n++] = L' '; }
        n += dz_quoted_word(line + n, word);
        dz_wpath_done(word, small);
    }
    line[n] = 0;
    return line;
}

// A copy of one of this program's handles for the started one to have; NULL where there is none.
static HANDLE dz_given(HANDLE h) {
    HANDLE copy = NULL;
    const HANDLE me = GetCurrentProcess();
    if (h == NULL || h == INVALID_HANDLE_VALUE
        || !DuplicateHandle(me, h, me, &copy, 0, TRUE, DUPLICATE_SAME_ACCESS)) { return NULL; }
    return copy;
}

// Start `file` with `line`, its output to `to` unless that is NULL. Its handle, or NULL.
static HANDLE dz_start_program(const wchar_t* file, wchar_t* line, HANDLE to) {
    // The three it has of this program's, and no other: a file open here is not held open there.
    HANDLE given[3];
    dz_startup s;
    memset(&s, 0, sizeof s);
    s.info.cb = sizeof s;
    size_t count = 0;
    if ((s.info.hStdInput = dz_given(GetStdHandle(STD_INPUT_HANDLE))) != NULL) { given[count++] = s.info.hStdInput; }
    if ((s.info.hStdOutput = dz_given(to != NULL ? to : GetStdHandle(STD_OUTPUT_HANDLE))) != NULL) { given[count++] = s.info.hStdOutput; }
    if ((s.info.hStdError = dz_given(GetStdHandle(STD_ERROR_HANDLE))) != NULL) { given[count++] = s.info.hStdError; }
    SIZE_T size = 0;
    InitializeProcThreadAttributeList(NULL, 1, 0, &size);
    s.given = (struct _PROC_THREAD_ATTRIBUTE_LIST*)malloc(size);
    const bool made = s.given != NULL && InitializeProcThreadAttributeList(s.given, 1, 0, &size);
    bool done = made;
    // A window's program has none of them, and what it starts opens a console of its own.
    if (made && count > 0) {
        s.info.dwFlags = STARTF_USESTDHANDLES;
        done = UpdateProcThreadAttribute(s.given, 0, DZ_ONLY_THESE_HANDLES, given, count * sizeof(HANDLE), NULL, NULL);
    }
    // A console that would show nothing, where what it prints is kept.
    const DWORD flags = DZ_HAS_ATTRIBUTES | (to != NULL && GetConsoleWindow() == NULL ? CREATE_NO_WINDOW : 0);
    PROCESS_INFORMATION started;
    memset(&started, 0, sizeof started);
    done = done && CreateProcessW(file, line, NULL, NULL, count > 0, flags, NULL, NULL, &s.info, &started);
    if (!done) { dz_io_failed_windows(); }
    if (made) { DeleteProcThreadAttributeList(s.given); }
    free(s.given);
    for (size_t i = 0; i < count; ++i) { CloseHandle(given[i]); }
    if (!done) { return NULL; }
    CloseHandle(started.hThread);
    return started.hProcess;
}

size_t dz_native_process_start(struct sl_u8 words, bool read) {
    fflush(stdout);
    wchar_t small[260];
    wchar_t* name = dz_wide(dz_str_of((const char*)words.ptr, strlen((const char*)words.ptr)), L"", small, sizeof small / sizeof small[0]);
    wchar_t* file = dz_find_program(name);
    dz_wpath_done(name, small);
    if (file == NULL) { return dz_no_process(IO_NOT_FOUND, DZ_IO_NO_PROGRAM); }
    // `CreateProcessW` would hand these to `cmd`, which reads the arguments as a line of its own.
    if (dz_ends_in(file, L".bat") || dz_ends_in(file, L".cmd")) {
        free(file);
        return dz_no_process(IO_OTHER, DZ_IO_SCRIPT);
    }
    wchar_t* line = dz_command_line(words);
    dz_child* child = (dz_child*)malloc(sizeof(dz_child));
    HANDLE from = NULL, to = NULL, process = NULL;
    if (line == NULL || child == NULL) {
        dz_no_process(IO_OTHER, ENOMEM);
    } else if (wcslen(line) > 32766) {
        dz_no_process(IO_OTHER, E2BIG);
    } else if (read && !CreatePipe(&from, &to, NULL, 0)) {
        dz_io_failed_windows();
    } else {
        process = dz_start_program(file, line, to);
    }
    // Nobody but the started program may hold this end, or the other never comes to its end.
    if (to != NULL) { CloseHandle(to); }
    free(line);
    free(file);
    if (process == NULL) {
        if (from != NULL) { CloseHandle(from); }
        free(child);
        return 0;
    }
    child->process = process;
    child->printed = from;
    dz_io_ok();
    return (size_t)(uintptr_t)child;
}

size_t dz_native_process_read(size_t handle, struct sl_u8 buf) {
    const dz_child* child = (const dz_child*)(uintptr_t)handle;
    DWORD n = 0;
    dz_io_ok();
    // A write of no bytes ends a read with none, which is not the end. The pipe is broken once nobody
    // has its other end, which is.
    while (n == 0) {
        if (!ReadFile(child->printed, buf.ptr, (DWORD)buf.len, &n, NULL)) {
            if (GetLastError() != ERROR_BROKEN_PIPE) { dz_io_failed_windows(); }
            return 0;
        }
    }
    return n;
}

int32_t dz_native_process_wait(size_t handle) {
    dz_child* child = (dz_child*)(uintptr_t)handle;
    DWORD code = 0;
    if (child->printed != NULL) { CloseHandle(child->printed); }
    dz_io_ok();
    if (WaitForSingleObject(child->process, INFINITE) != WAIT_OBJECT_0
        || !GetExitCodeProcess(child->process, &code)) { dz_io_failed_windows(); }
    CloseHandle(child->process);
    free(child);
    return (int32_t)code;
}
#elif defined(__EMSCRIPTEN__)
size_t dz_native_process_start(struct sl_u8 words, bool read) {
    (void)words;
    (void)read;
    return dz_no_process(IO_OTHER, DZ_IO_PAGE);
}
size_t dz_native_process_read(size_t handle, struct sl_u8 buf) {
    (void)handle;
    (void)buf;
    return 0;
}
int32_t dz_native_process_wait(size_t handle) { return (int32_t)handle; }
#else
typedef struct dz_child {
    pid_t id;
    int printed;  // Where what it prints is read from; -1 where it is not.
} dz_child;

// Held from where a pipe is made to where the program that has it is started: one started in between by
// another thread would keep the pipe open, and the end of it never come.
static pthread_mutex_t dz_process_lock = PTHREAD_MUTEX_INITIALIZER;

#if defined(__APPLE__)
// A library of macOS has no `environ` of its own.
#define DZ_ENVIRON (*_NSGetEnviron())
#else
extern char** environ;
#define DZ_ENVIRON environ
#endif

size_t dz_native_process_start(struct sl_u8 words, bool read) {
    fflush(stdout);
    size_t count = 0;
    for (const char* w = (const char*)words.ptr; w != NULL; w = dz_word_after(w, words)) { ++count; }
    char** args = (char**)malloc((count + 1) * sizeof(char*));
    dz_child* child = (dz_child*)malloc(sizeof(dz_child));
    if (args == NULL || child == NULL) {
        free(args);
        free(child);
        return dz_no_process(IO_OTHER, ENOMEM);
    }
    count = 0;
    for (const char* w = (const char*)words.ptr; w != NULL; w = dz_word_after(w, words)) {
        args[count++] = (char*)(uintptr_t)w;
    }
    args[count] = NULL;

    posix_spawn_file_actions_t files;
    posix_spawnattr_t how;
    posix_spawn_file_actions_init(&files);
    posix_spawnattr_init(&how);
#if defined(__APPLE__)
    // The three it has of this program's, and no other: a file open here is not held open there.
    // Elsewhere each is opened so that it is not (`dz_native_file_open`).
    posix_spawnattr_setflags(&how, POSIX_SPAWN_CLOEXEC_DEFAULT);
    for (int i = 0; i < 3; ++i) {
        if (!(read && i == 1) && fcntl(i, F_GETFD) >= 0) { posix_spawn_file_actions_addinherit_np(&files, i); }
    }
#endif
    int ends[2] = {-1, -1};
    pthread_mutex_lock(&dz_process_lock);
    int why = read && pipe(ends) != 0 ? errno : 0;
    if (why == 0) {
        if (read) {
            fcntl(ends[0], F_SETFD, FD_CLOEXEC);
            fcntl(ends[1], F_SETFD, FD_CLOEXEC);
            posix_spawn_file_actions_adddup2(&files, ends[1], STDOUT_FILENO);
        }
        pthread_mutex_lock(&dz_env_lock);
        why = posix_spawnp(&child->id, args[0], &files, &how, args, DZ_ENVIRON);
        pthread_mutex_unlock(&dz_env_lock);
    }
    if (ends[1] >= 0) { close(ends[1]); }
    pthread_mutex_unlock(&dz_process_lock);
    posix_spawnattr_destroy(&how);
    posix_spawn_file_actions_destroy(&files);
    free(args);
    if (why != 0) {
        if (ends[0] >= 0) { close(ends[0]); }
        free(child);
        errno = why;
        dz_io_failed();
        return why == ENOENT || why == ENOTDIR ? dz_no_process(IO_NOT_FOUND, DZ_IO_NO_PROGRAM) : 0;
    }
    child->printed = ends[0];
    dz_io_ok();
    return (size_t)(uintptr_t)child;
}

size_t dz_native_process_read(size_t handle, struct sl_u8 buf) {
    const dz_child* child = (const dz_child*)(uintptr_t)handle;
    dz_io_ok();
    for (;;) {
        const ssize_t n = read(child->printed, buf.ptr, buf.len);
        if (n >= 0) { return (size_t)n; }
        if (errno != EINTR) {
            dz_io_failed();
            return 0;
        }
    }
}

// One that a signal ended has 128 and the signal's number for a code, as shells say it.
int32_t dz_native_process_wait(size_t handle) {
    dz_child* child = (dz_child*)(uintptr_t)handle;
    const pid_t id = child->id;
    if (child->printed >= 0) { close(child->printed); }
    free(child);
    int status = 0;
    while (waitpid(id, &status, 0) < 0) {
        if (errno != EINTR) {
            dz_io_failed();
            return 0;
        }
    }
    dz_io_ok();
    return WIFSIGNALED(status) ? 128 + WTERMSIG(status) : WEXITSTATUS(status);
}
#endif

