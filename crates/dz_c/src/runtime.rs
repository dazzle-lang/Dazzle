//! The C runtime (T-0338): what the C++ backend's shim gave its output (`dz_cpp`, removed
//! in T-0342), in C11, and the natives of `std` (`extern fn`, spec §7.2, §16.4) as the program
//! needs them. A native not written here yet stops the build with its name.

/// `dz_rt.h`, which the program's file and the runtime's include.
pub const RT_H: &str = include_str!("runtime/dz_rt.h");

/// `dz_rt.c`, one file built of these, in this order: a later one uses what an earlier one
/// declares.
pub const RT_C: &str = concat!(
    include_str!("runtime/start.c"),
    include_str!("runtime/digits.c"),
    include_str!("runtime/natives.c"),
    include_str!("runtime/files.c"),
    include_str!("runtime/process.c"),
    include_str!("runtime/lock.c"),
    include_str!("runtime/threads.c"),
    include_str!("runtime/workers.c"),
    include_str!("runtime/clock_and_pages.c"),
    include_str!("runtime/profile.c"),
    include_str!("runtime/hot.c"),
    include_str!("runtime/reshape.c"),
    include_str!("runtime/swap.c"),
    include_str!("runtime/program.c"),
);

/// The prototype of native `name`, for the program's file; `None` for one not written yet.
pub fn native_proto(name: &str) -> Option<&'static str> {
    Some(match name {
        "stream_write" => "void dz_native_stream_write(int32_t which, dz_str text);",
        // The log (spec §12.9): a `LogLevel` is its number.
        "log_write" => "void dz_native_log_write(uint32_t level, dz_str text, dz_loc where);",
        "log_keep" => "uint8_t* dz_native_log_keep(uint8_t* kept, dz_str text);",
        "log_write_kept" => {
            "void dz_native_log_write_kept(uint32_t level, uint8_t* kept, dz_loc where);"
        }
        "log_stderr" => "void dz_native_log_stderr(uint32_t level, dz_str text, dz_loc where);",
        "log_set_sink" => {
            "void dz_native_log_set_sink(void (*sink)(uint32_t, dz_str, dz_loc));"
        }
        "process_arg_count" => "size_t dz_native_process_arg_count(void);",
        "process_arg" => "dz_str dz_native_process_arg(size_t index);",
        "cstr_text" => "dz_str dz_native_cstr_text(const char* s);",
        "format_float" => {
            "size_t dz_native_format_float(double value, int32_t precision, bool single, sl_u8 out);"
        }
        "io_last_error" => "uint32_t dz_native_io_last_error(void);",
        "io_last_reason" => "dz_str dz_native_io_last_reason(void);",
        "file_open" => "size_t dz_native_file_open(dz_str path, uint32_t mode);",
        "file_close" => "void dz_native_file_close(size_t handle);",
        "file_read" => "size_t dz_native_file_read(size_t handle, sl_u8 buf);",
        "file_write" => "size_t dz_native_file_write(size_t handle, sl_u8 data);",
        "file_seek" => "bool dz_native_file_seek(size_t handle, uint64_t position);",
        "file_position" => "uint64_t dz_native_file_position(size_t handle);",
        "file_size" => "uint64_t dz_native_file_size(size_t handle);",
        "file_flush" => "bool dz_native_file_flush(size_t handle);",
        "file_lock" => "size_t dz_native_file_lock(dz_str path);",
        "file_unlock" => "void dz_native_file_unlock(size_t handle);",
        "file_remove" => "bool dz_native_file_remove(dz_str path);",
        "file_rename" => "bool dz_native_file_rename(dz_str from, dz_str to);",
        "file_copy" => "bool dz_native_file_copy(dz_str from, dz_str to);",
        "path_exists" => "bool dz_native_path_exists(dz_str path);",
        "path_is_file" => "bool dz_native_path_is_file(dz_str path);",
        "path_is_dir" => "bool dz_native_path_is_dir(dz_str path);",
        "dir_create" => "bool dz_native_dir_create(dz_str path);",
        "dir_remove" => "bool dz_native_dir_remove(dz_str path);",
        "path_modified_nanos" => "uint64_t dz_native_path_modified_nanos(dz_str path);",
        "dir_open" => "size_t dz_native_dir_open(dz_str path);",
        "dir_next" => "struct opt_str dz_native_dir_next(size_t handle);",
        "dir_close" => "void dz_native_dir_close(size_t handle);",
        "text_find" => "size_t dz_native_text_find(dz_str hay, dz_str needle, size_t from);",
        "text_parse_f64" => "struct opt_f64 dz_native_text_parse_f64(dz_str text);",
        "text_parse_f32" => "struct opt_f32 dz_native_text_parse_f32(dz_str text);",
        "text_parse_quick" => "struct opt_f64 dz_native_text_parse_quick(dz_str text);",
        "process_env" => "struct opt_str dz_native_process_env(dz_str name);",
        "process_env_done" => "void dz_native_process_env_done(dz_str value);",
        "process_set_env" => "bool dz_native_process_set_env(dz_str name, dz_str value);",
        "process_exit" => "DZ_NORETURN void dz_native_process_exit(int32_t code);",
        "process_start" => "size_t dz_native_process_start(sl_u8 words, bool read);",
        "process_read" => "size_t dz_native_process_read(size_t handle, sl_u8 buf);",
        "process_wait" => "int32_t dz_native_process_wait(size_t handle);",
        "program_start" => "int32_t dz_native_program_start(void);",
        "program_state" => "void* dz_native_program_state(void);",
        "program_goes_on" => "bool dz_native_program_goes_on(void);",
        "program_should_return" => "bool dz_native_program_should_return(void);",
        "program_end" => "void dz_native_program_end(void);",
        "output_flush" => "void dz_native_output_flush(void);",
        "output_write" => "bool dz_native_output_write(sl_u8 bytes);",
        "input_hold" => "void dz_native_input_hold(void);",
        "input_let_go" => "void dz_native_input_let_go(void);",
        "input_read" => "size_t dz_native_input_read(sl_u8 buf, bool line);",
        "write_main_error" => "void dz_native_write_main_error(dz_str message, dz_loc where);",
        "memory_tracker_lock" => "void dz_native_memory_tracker_lock(void);",
        "mutex_lock" => "void dz_native_mutex_lock(size_t* state);",
        "mutex_lock_waited" => "bool dz_native_mutex_lock_waited(size_t* state);",
        "thread_number" => "size_t dz_native_thread_number(void);",
        "mutex_unlock" => "void dz_native_mutex_unlock(size_t* state);",
        "signal_wait" => "void dz_native_signal_wait(size_t* signal, size_t* lock);",
        "signal_notify" => "void dz_native_signal_notify(size_t* signal);",
        "parallel_ranges" => {
            "size_t dz_native_parallel_ranges(size_t count, uint64_t at_most);"
        }
        "thread_start" => {
            "size_t dz_native_thread_start(void (*entry)(uint8_t*), uint8_t* context);"
        }
        "thread_join" => "void dz_native_thread_join(size_t handle);",
        "thread_detach" => "void dz_native_thread_detach(size_t handle);",
        "memory_tracker_unlock" => "void dz_native_memory_tracker_unlock(void);",
        // Defined in `dz_rt.h`, `static inline`, so the C compiler folds them away in a build
        // that does not check (T-0370).
        "memory_checking" => "static inline bool dz_native_memory_checking(void);",
        "memory_poison" => "static inline void dz_native_memory_poison(uint8_t* p, size_t n);",
        "memory_unpoison" => {
            "static inline void dz_native_memory_unpoison(uint8_t* p, size_t n);"
        }
        "memory_poisoned" => {
            "static inline bool dz_native_memory_poisoned(const uint8_t* p, size_t n);"
        }
        "rc_count_add" => "void dz_native_rc_count_add(size_t* count);",
        "rc_count_release" => "bool dz_native_rc_count_release(size_t* count);",
        "rc_count_load" => "size_t dz_native_rc_count_load(const size_t* count);",
        "rc_count_add_unless_zero" => "bool dz_native_rc_count_add_unless_zero(size_t* count);",
        // Defined for a program whose code can be swapped alone, as nothing else asks (`hot.c`).
        "reload_first" => "bool dz_native_reload_first(uint8_t* at);",
        "reshape_value" => {
            "void dz_native_reshape_value(void* how, uint8_t* from, uint8_t* to);"
        }
        "reshape_look" => "void dz_native_reshape_look(void* how, uint8_t* at);",
        "reshape_meet" => {
            "bool dz_native_reshape_meet(void* how, uint8_t* block, void (*made)(uint8_t*), void (*as)(uint8_t*), bool weak);"
        }
        "reshape_moved" => "size_t dz_native_reshape_moved(void* how, uint8_t* block);",
        "reshape_moves" => {
            "void dz_native_reshape_moves(void* how, uint8_t* block, uint8_t* to);"
        }
        "monotonic_nanos" => "uint64_t dz_native_monotonic_nanos(void);",
        "unix_nanos" => "uint64_t dz_native_unix_nanos(void);",
        "sleep_nanos" => "void dz_native_sleep_nanos(uint64_t nanos);",
        "pages_reserve" => "uint8_t* dz_native_pages_reserve(size_t size);",
        "pages_commit" => "bool dz_native_pages_commit(uint8_t* p, size_t size);",
        "pages_release" => "void dz_native_pages_release(uint8_t* p, size_t size);",
        "pages_decommit" => "void dz_native_pages_decommit(uint8_t* p, size_t size);",
        "pages_discard" => "void dz_native_pages_discard(uint8_t* p, size_t size);",
        "pages_reuse" => "void dz_native_pages_reuse(uint8_t* p, size_t size);",
        "pages_small" => "void dz_native_pages_small(uint8_t* p, size_t size);",
        // A profiled build's alone (T-0511), called where `std`'s `PROFILE` is on.
        "profile_count" => "void dz_native_profile_count(bool region, size_t bytes);",
        "profile_malloc" => "uint8_t* dz_native_profile_malloc(size_t size);",
        "profile_realloc" => "uint8_t* dz_native_profile_realloc(uint8_t* p, size_t size);",
        "profile_free" => "void dz_native_profile_free(uint8_t* p);",
        "profile_totals" => "void dz_native_profile_totals(int64_t* out);",
        "profile_zone_start" => "uint64_t dz_native_profile_zone_start(void);",
        "profile_zone_calls" => "uint64_t dz_native_profile_zone_calls(void);",
        "profile_zone_end" => {
            "void dz_native_profile_zone_end(dz_str name, uint64_t start, uint64_t calls);"
        }
        "profile_log_lines" => "uint64_t dz_native_profile_log_lines(void);",
        "profile_log_line" => {
            "bool dz_native_profile_log_line(uint64_t number, int64_t* out, uint8_t* text);"
        }
        "profile_log_file" => "dz_str dz_native_profile_log_file(uint64_t number);",
        "profile_rows" => "size_t dz_native_profile_rows(uint32_t table);",
        "profile_row" => "void dz_native_profile_row(uint32_t table, size_t id, int64_t* out);",
        "profile_row_name" => "dz_str dz_native_profile_row_name(uint32_t table, size_t id);",
        "profile_row_file" => "dz_str dz_native_profile_row_file(uint32_t table, size_t id);",
        "profile_region" => {
            "void dz_native_profile_region(size_t site, size_t before, size_t now, int64_t stack);"
        }
        // And its waits (T-0515), which `Lower::timed_wait` calls in the others' place.
        "profile_lock_mutex" => "void dz_native_profile_lock_mutex(size_t* state);",
        "profile_lock_once" => "void dz_native_profile_lock_once(size_t* state);",
        "profile_lock_channel" => "void dz_native_profile_lock_channel(size_t* state);",
        "profile_lock_region" => "bool dz_native_profile_lock_region(size_t* state);",
        "profile_signal_wait" => {
            "void dz_native_profile_signal_wait(size_t* signal, size_t* lock);"
        }
        "pages_granularity" => "size_t dz_native_pages_granularity(void);",
        "atomic_load" => {
            "void dz_native_atomic_load(const uint8_t* target, uint8_t* out, size_t width);"
        }
        "atomic_store" => {
            "void dz_native_atomic_store(uint8_t* target, const uint8_t* value, size_t width);"
        }
        "atomic_swap" => {
            "void dz_native_atomic_swap(uint8_t* target, const uint8_t* value, uint8_t* out, \
             size_t width);"
        }
        "atomic_compare_exchange" => {
            "void dz_native_atomic_compare_exchange(uint8_t* target, const uint8_t* expected, \
             const uint8_t* value, uint8_t* out, size_t width);"
        }
        "atomic_add" => {
            "void dz_native_atomic_add(uint8_t* target, const uint8_t* value, uint8_t* out, \
             size_t width);"
        }
        "atomic_sub" => {
            "void dz_native_atomic_sub(uint8_t* target, const uint8_t* value, uint8_t* out, \
             size_t width);"
        }
        _ => return None,
    })
}
