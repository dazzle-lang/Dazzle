// The program, for a library that hands its events to something else that calls them (spec §3.1): what
// `std`'s `Program` does. `main` says where all of it is, or `dz_hot_main`.
static dz_program_parts dz_program;
static bool dz_program_has;

void dz_program_is(dz_program_parts parts) { dz_program = parts; }

int32_t dz_native_program_start(void) {
    if (dz_program.start == NULL || dz_program_has) {
        dz_panic(dz_program_has ? "`Program::start` called twice" : "`Program::start` outside of an `on run`");
    }
    const int code = dz_program.start(dz_program.state);
    dz_program_has = code == 0;
#if defined(DZ_SWAP)
    if (code == 0) { dz_hot_started(); }
#endif
    return code;
}

void* dz_native_program_state(void) { return dz_program_has ? dz_program.state : NULL; }

bool dz_native_program_goes_on(void) {
#if defined(DZ_SWAP)
    return dz_program_has && dz_hot_between();
#else
    return dz_program_has;
#endif
}

bool dz_native_program_should_return(void) {
#if defined(DZ_SWAP)
    return dz_hot_calls_back();
#else
    return false;
#endif
}

void dz_native_program_end(void) {
    if (!dz_program_has) { return; }
    dz_program_has = false;
    if (dz_program.drop != NULL) { dz_program.drop(dz_program.state); }
}
