// The program's state in new code where one of its types has changed (`dz dev`, spec §17.6, T-1583;
// `shape.rs` says what the compiler writes for it). The old code's rows and the new code's are put side by
// side, from the state down, and matched by name. First what is to be done is found, with nothing
// touched: a change that cannot be made starts the program again, and says why. Then the state is written
// anew, a field at a time: what a type kept is copied, what is new gets its default, and what is gone is
// dropped by the code that had it. That goes first, everywhere, while all is as that code knows it.
//
// What an `Rc` shares is moved once, and whatever shares it is given its new address, so all that do must be
// found (T-1588): they are counted, and one the counts know of and this does not, a thread's or one in a
// library's own memory, starts the program again. A static is moved to the room the new code has for it.
#if defined(DZ_SWAP)
enum { DZ_PLAIN, DZ_HELD, DZ_STRUCT, DZ_RIGID, DZ_TUPLE, DZ_ARRAY, DZ_OPTIONAL, DZ_UNION, DZ_ENUM, DZ_KEEPER, DZ_FUNCTION };

// A type both have. `changed` is itself another, or holds one that is.
typedef struct dz_hot_pair { const dz_hot_shape* was; bool met, changed, seen; } dz_hot_pair;

// The block of an `Rc`: what was met that shares it, and where it is once it is moved.
typedef struct dz_hot_block { uint8_t* at; uint8_t* moved; size_t strong, weak; int pass; const char* shown; } dz_hot_block;

// What a walk over the values as they are does: finds what is in the way, or drops what is gone.
enum { DZ_LOOKS = 1, DZ_DROPS };

typedef struct dz_hot_move {
    const dz_hot_code* old;
    const dz_hot_code* new;
    // One for each of the new code's rows.
    dz_hot_pair* pairs;
    // A table by address.
    dz_hot_block* blocks;
    size_t block_count, block_room;
    int pass;
    bool stuck;
    char* why;
    size_t room;
} dz_hot_move;

static void dz_hot_move_end(dz_hot_move* m) {
    free(m->pairs);
    free(m->blocks);
    memset(m, 0, sizeof *m);
}

static dz_hot_block* dz_hot_block_of(dz_hot_move* m, uint8_t* at) {
    if (m->block_count * 2 >= m->block_room) {
        dz_hot_block* old = m->blocks;
        const size_t had = m->block_room;
        m->block_room = had == 0 ? 256 : had * 2;
        m->blocks = (dz_hot_block*)calloc(m->block_room, sizeof *m->blocks);
        if (m->blocks == NULL) { dz_panic("no memory left to reload the program in"); }
        m->block_count = 0;
        for (size_t i = 0; i < had; i++) {
            if (old[i].at != NULL) { *dz_hot_block_of(m, old[i].at) = old[i]; }
        }
        free(old);
    }
    size_t i = ((uintptr_t)at >> 4) * 11400714819323198485u % m->block_room;
    while (m->blocks[i].at != NULL && m->blocks[i].at != at) { i = (i + 1) % m->block_room; }
    if (m->blocks[i].at == NULL) {
        m->blocks[i].at = at;
        m->block_count++;
    }
    return &m->blocks[i];
}

static const dz_hot_static* dz_hot_static_of(const dz_hot_code* code, const char* name) {
    for (size_t i = 0; i < code->static_count; i++) {
        if (dz_hot_same(code->statics[i].name, name)) { return &code->statics[i]; }
    }
    return NULL;
}

// The byte that says whether the static `name` is built, in `code`; NULL if a constant is all it starts as.
static const dz_hot_static* dz_hot_built_of(const dz_hot_code* code, const char* name) {
    char state[1024];
    snprintf(state, sizeof state, "%s#state", name);
    return dz_hot_static_of(code, state);
}

static const dz_hot_shape* dz_hot_shape_of(const dz_hot_code* code, const char* name) {
    size_t from = 0, to = code->shape_count;
    while (from < to) {
        const size_t mid = from + (to - from) / 2;
        const int c = strcmp(code->shapes[mid].name, name);
        if (c == 0) { return &code->shapes[mid]; }
        if (c < 0) { from = mid + 1; } else { to = mid; }
    }
    return NULL;
}

// What `code` says the type `name` is; NULL if it has none.
static const char* dz_hot_says(const dz_hot_code* code, const char* name) {
    size_t from = 0, to = code->type_count;
    while (from < to) {
        const size_t mid = from + (to - from) / 2;
        const int c = strcmp(code->types[mid].name, name);
        if (c == 0) { return code->types[mid].is; }
        if (c < 0) { from = mid + 1; } else { to = mid; }
    }
    return NULL;
}

static dz_hot_pair* dz_hot_pair_of(dz_hot_move* m, const dz_hot_shape* s) { return &m->pairs[s - m->new->shapes]; }

// Where the parts of the variant that part `i` of `s` is of begin; 0 in anything but a union.
static size_t dz_hot_variant_of(const dz_hot_shape* s, size_t i) {
    if (s->kind != DZ_UNION) { return 0; }
    while (i > 0 && s->parts[i].type[0] != 0) { i--; }
    return i;
}

static const dz_hot_part* dz_hot_marker(const dz_hot_shape* s, const char* name) {
    for (size_t i = 0; i < s->part_count; i++) {
        if (s->parts[i].type[0] == 0 && dz_hot_same(s->parts[i].name, name)) { return &s->parts[i]; }
    }
    return NULL;
}

// The part of `other` that part `i` of `s` is: of that name, and that type unless `any`.
static const dz_hot_part* dz_hot_match(const dz_hot_shape* s, size_t i, const dz_hot_shape* other, bool any) {
    const dz_hot_part* p = &s->parts[i];
    size_t j = 0;
    if (s->kind == DZ_UNION) {
        const dz_hot_part* v = dz_hot_marker(other, s->parts[dz_hot_variant_of(s, i)].name);
        if (v == NULL) { return NULL; }
        j = (size_t)(v - other->parts) + 1;
    }
    for (; j < other->part_count; j++) {
        const dz_hot_part* o = &other->parts[j];
        if (o->type[0] == 0) {
            if (s->kind == DZ_UNION) { return NULL; }
            continue;
        }
        if (dz_hot_same(o->name, p->name) && (any || dz_hot_same(o->type, p->type))) { return o; }
    }
    return NULL;
}

// Every type that the state has in both, from `s` down.
static void dz_hot_meet(dz_hot_move* m, const dz_hot_shape* s) {
    dz_hot_pair* p = dz_hot_pair_of(m, s);
    if (p->met) { return; }
    p->was = dz_hot_shape_of(m->old, s->name);
    if (p->was == NULL) { return; }
    p->met = true;
    p->changed = p->was->is != s->is;
    for (size_t i = 0; i < s->part_count; i++) {
        if (s->parts[i].type[0] == 0 || dz_hot_match(s, i, p->was, false) == NULL) { continue; }
        const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[i].type);
        if (t != NULL) { dz_hot_meet(m, t); }
    }
}

// The type of part `i` of `s`, where it was there before and has changed.
static const dz_hot_shape* dz_hot_changed_part(dz_hot_move* m, const dz_hot_shape* s, size_t i) {
    if (s->parts[i].type[0] == 0) { return NULL; }
    const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[i].type);
    if (t == NULL || !dz_hot_pair_of(m, t)->changed) { return NULL; }
    return dz_hot_match(s, i, dz_hot_pair_of(m, s)->was, false) == NULL ? NULL : t;
}

static const char* dz_hot_is(const dz_hot_code* code, const char* name) {
    const char* is = dz_hot_says(code, name);
    return is == NULL ? "" : is;
}

// The first type in `s`, or `s`, that is itself another. A type may be in what it holds, so each is seen once.
static const dz_hot_shape* dz_hot_origin(dz_hot_move* m, const dz_hot_shape* s) {
    dz_hot_pair* p = dz_hot_pair_of(m, s);
    if (p->seen) { return NULL; }
    p->seen = true;
    if (p->was->is != s->is && s->kind != DZ_FUNCTION) { return s; }
    for (size_t i = 0; i < s->part_count; i++) {
        const dz_hot_shape* t = dz_hot_changed_part(m, s, i);
        const dz_hot_shape* o = t == NULL ? NULL : dz_hot_origin(m, t);
        if (o != NULL) { return o; }
    }
    return NULL;
}

// What changed in `s`.
static void dz_hot_changed_how(dz_hot_move* m, const dz_hot_shape* s, char* why, size_t room) {
    for (size_t i = 0; i < m->new->shape_count; i++) { m->pairs[i].seen = false; }
    const dz_hot_shape* o = dz_hot_origin(m, s);
    if (o == NULL) {
        snprintf(why, room, "`%s` has changed", s->shown);
        return;
    }
    dz_hot_differs(dz_hot_is(m->old, o->name), dz_hot_is(m->new, o->name), why, room, o->shown);
}

// Says who has `held`, which cannot be written anew: a field, or a static.
static void dz_hot_who(dz_hot_move* m, const dz_hot_shape* held, char* who, size_t room) {
    snprintf(who, room, "a `%s`", held->shown);
    for (size_t i = 0; i < m->new->shape_count; i++) {
        const dz_hot_shape* s = &m->new->shapes[i];
        if (!dz_hot_pair_of(m, s)->met || (s->kind != DZ_STRUCT && s->kind != DZ_RIGID && s->kind != DZ_HELD)) { continue; }
        for (size_t j = 0; j < s->part_count; j++) {
            if (!dz_hot_same(s->parts[j].type, held->name)) { continue; }
            // `Rc<Unit>` says more of it than the pointer in it does.
            if (strchr(s->shown, '<') != NULL) {
                snprintf(who, room, "a `%s`", s->shown);
                return;
            }
            if (s->kind != DZ_HELD) { snprintf(who, room, "`%s.%s`", s->shown, s->parts[j].name); }
        }
    }
}

// Whether `f` is of the C type `type`: its own begins with that, and goes on with what it is lent.
static bool dz_hot_fn_is(const dz_hot_fn* f, const char* type) {
    const size_t n = strlen(type);
    return strncmp(f->type, type, n) == 0 && f->type[n] == ' ';
}

// The new code's function by the name of `f`, and of its C type.
static const dz_hot_fn* dz_hot_fn_now(const dz_hot_move* m, const dz_hot_fn* f, const char* type) {
    for (size_t i = 0; i < m->new->fn_count; i++) {
        if (dz_hot_same(m->new->fns[i].name, f->name) && dz_hot_fn_is(&m->new->fns[i], type)) { return &m->new->fns[i]; }
    }
    return NULL;
}

// `LEVEL` of `game::LEVEL`.
static const char* dz_hot_last(const char* path) {
    const char* at = path;
    for (const char* p = path; *p != 0; p++) {
        if (*p == ':') { at = p + 1; }
    }
    return at;
}

// Why the static `name`, of a type that changed, cannot be moved; NULL where it can. Code from before
// would go on with the one there was, so there may be none that is still to run and may use it.
static const char* dz_hot_static_stays(const dz_hot_move* m, const char* name) {
    const dz_hot_static* now = dz_hot_static_of(m->new, name);
    if (now == NULL || dz_hot_static_of(m->old, name) == NULL) { return ", which is not to be found"; }
    if (now->held == 1) { return " for each thread"; }
    if (now->held == 2) { return ", which other threads may be using"; }
    if (now->held == 3 && m->new->run != NULL) { return ", which its library is using"; }
    for (size_t c = 0; c < dz_hot_count; c++) {
        const dz_hot_code* old = dz_hot_codes[c];
        for (size_t i = 0; i < old->fn_count; i++) {
            bool found = false;
            for (size_t j = 0; j < m->new->fn_count && !found; j++) { found = dz_hot_same(m->new->fns[j].name, old->fns[i].name); }
            if (!found) { return ", which a function that was a value and is one no more may use"; }
        }
        for (size_t i = 0; i < old->table_count; i++) {
            bool found = false;
            for (size_t j = 0; j < m->new->table_count && !found; j++) { found = dz_hot_same(m->new->tables[j].name, old->tables[i].name); }
            if (!found) { return ", which a method of a type that is gone may use"; }
        }
        for (size_t i = 0; i < old->static_count; i++) {
            if (old->statics[i].ends_there && dz_hot_static_of(m->new, old->statics[i].name) == NULL) {
                return ", which the drop of a static that is gone may use";
            }
        }
    }
    return NULL;
}

// Whether `name` and all it holds is in both as it was.
static bool dz_hot_alike(dz_hot_move* m, const dz_hot_code* old, const char* name) {
    const dz_hot_shape* s = dz_hot_shape_of(m->new, name);
    const dz_hot_shape* o = dz_hot_shape_of(old, name);
    if (s == NULL || o == NULL) { return s == o; }
    dz_hot_pair* p = dz_hot_pair_of(m, s);
    if (p->seen) { return true; }
    p->seen = true;
    if (s->is != o->is || s->kind != o->kind || s->part_count != o->part_count) { return false; }
    for (size_t i = 0; i < s->part_count; i++) {
        if (!dz_hot_same(s->parts[i].name, o->parts[i].name) || !dz_hot_same(s->parts[i].type, o->parts[i].type)) { return false; }
        if (s->parts[i].type[0] != 0 && !dz_hot_alike(m, old, s->parts[i].type)) { return false; }
    }
    return true;
}

// Why no value at all of the changed type `s` can be written as the new code has it; false where one may be.
// `dz_hot_look` asks about each there is.
static bool dz_hot_stuck(dz_hot_move* m, const dz_hot_shape* s, char* why, size_t room) {
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    char how[2048], who[512];
    dz_hot_changed_how(m, s, how, sizeof how);
    if (dz_hot_same(s->name, "~statics")) {
        for (size_t i = 0; i < s->part_count; i++) {
            const dz_hot_shape* t = dz_hot_changed_part(m, s, i);
            const char* because = t == NULL ? NULL : dz_hot_static_stays(m, s->parts[i].name);
            if (because == NULL) { continue; }
            dz_hot_changed_how(m, t, how, sizeof how);
            snprintf(why, room, "%s, and the static `%s` holds one%s", how, dz_hot_last(s->parts[i].name), because);
            return true;
        }
        return false;
    }
    if (s->kind == DZ_HELD) {
        dz_hot_who(m, s, who, sizeof who);
        snprintf(why, room, "%s, and %s points at one", how, who);
        return true;
    }
    if (s->kind == DZ_RIGID || s->kind != was->kind || !dz_hot_same(s->fixed, was->fixed)
        || (s->kind == DZ_KEEPER && s->is != was->is)) {
        snprintf(why, room, "%s", how);
        return true;
    }
    if (s->kind == DZ_KEEPER) {
        // All but the last: a map's keys.
        for (size_t i = 0; i + 1 < s->part_count; i++) {
            if (dz_hot_changed_part(m, s, i) != NULL) {
                snprintf(why, room, "%s, and a `%s` has it in its keys", how, s->shown);
                return true;
            }
        }
        return false;
    }
    for (size_t i = 0; i < s->part_count; i++) {
        const dz_hot_part* p = &s->parts[i];
        if (p->type[0] == 0 || dz_hot_match(s, i, was, false) == NULL) { continue; }
        const dz_hot_shape* t = dz_hot_shape_of(m->new, p->type);
        if (t != NULL && t->kind == DZ_HELD && t->count != 0) {
            snprintf(why, room, "%s, and holds a C++ `%s`, which stays where it is", how, t->shown);
            return true;
        }
    }
    return false;
}

// Whether the optional at `at` has a value: the flag is a number of its own size, and only its being zero is
// said.
static bool dz_hot_has(const dz_hot_shape* was, const char* at) {
    for (size_t i = 0; i < was->count; i++) {
        if (at[was->parts[1].at + i] != 0) { return true; }
    }
    return false;
}

// The number of the variant that the enum at `at` is; `part_count` where it is no variant's.
static size_t dz_hot_enum_of(const dz_hot_shape* was, const char* at, uint64_t* n) {
    *n = 0;
    memcpy(n, at, was->count);
    const uint64_t mask = was->count >= sizeof *n ? ~UINT64_C(0) : (UINT64_C(1) << (8 * was->count)) - 1;
    size_t i = 0;
    while (i < was->part_count && (was->parts[i].at & mask) != *n) { i++; }
    return i;
}

static size_t dz_hot_union_of(const dz_hot_shape* was, const char* at) {
    uint32_t tag;
    memcpy(&tag, at, sizeof tag);
    size_t v = 0;
    while (v < was->part_count && !(was->parts[v].type[0] == 0 && was->parts[v].at == tag)) { v++; }
    if (v == was->part_count) { dz_panic("a union with no variant that `dz dev` knows"); }
    return v;
}

// The function `f` of any code there has been; NULL for one that is C's.
static const dz_hot_fn* dz_hot_known_fn(const dz_hot_move* m, dz_hot_any f) {
    for (size_t c = 0; c <= dz_hot_count; c++) {
        const dz_hot_code* code = c == dz_hot_count ? m->new : dz_hot_codes[c];
        for (size_t i = 0; f != NULL && i < code->fn_count; i++) {
            if (code->fns[i].here == f) { return &code->fns[i]; }
        }
    }
    return NULL;
}

typedef struct dz_hot_how { dz_hot_move* move; const dz_hot_shape* of; } dz_hot_how;

static void dz_hot_convert(dz_hot_move* m, const dz_hot_shape* s, char* from, char* to);
static void dz_hot_look(dz_hot_move* m, const dz_hot_shape* s, char* at);

void dz_native_reshape_look(void* how, uint8_t* at) {
    const dz_hot_how* h = (const dz_hot_how*)how;
    dz_hot_look(h->move, h->of, (char*)at);
}

bool dz_native_reshape_meet(void* how, uint8_t* block, void (*made)(uint8_t*), void (*as)(uint8_t*), bool weak) {
    const dz_hot_how* h = (const dz_hot_how*)how;
    dz_hot_move* m = h->move;
    dz_hot_block* b = dz_hot_block_of(m, block);
    const bool first = b->pass != m->pass;
    b->pass = m->pass;
    if (m->pass != DZ_LOOKS) { return first; }
    b->shown = h->of->shown;
    if (weak) { b->weak++; } else { b->strong++; }
    const dz_hot_fn* was = dz_hot_known_fn(m, (dz_hot_any)made);
    const dz_hot_fn* is = dz_hot_known_fn(m, (dz_hot_any)as);
    if (!m->stuck && (was == NULL || is == NULL || !dz_hot_same(was->name, is->name))) {
        char what[2048];
        dz_hot_changed_how(m, h->of, what, sizeof what);
        snprintf(m->why, m->room, "%s, and an `Rc` shares one as the `%s` that another type is based on", what, h->of->shown);
        m->stuck = true;
    }
    return first && !m->stuck;
}

size_t dz_native_reshape_moved(void* how, uint8_t* block) {
    return (size_t)(uintptr_t)dz_hot_block_of(((const dz_hot_how*)how)->move, block)->moved;
}

void dz_native_reshape_moves(void* how, uint8_t* block, uint8_t* to) {
    dz_hot_block_of(((const dz_hot_how*)how)->move, block)->moved = to;
}

void dz_native_reshape_value(void* how, uint8_t* from, uint8_t* to) {
    const dz_hot_how* h = (const dz_hot_how*)how;
    dz_hot_convert(h->move, h->of, (char*)from, (char*)to);
}

static void dz_hot_look_stuck(dz_hot_move* m, const char* text) {
    snprintf(m->why, m->room, "%s", text);
    m->stuck = true;
}

// The parts of the old code's `s` from `was_i` on, to the next variant's, in the value at `at`; the new
// code's are from `i` on.
static void dz_hot_look_parts(dz_hot_move* m, const dz_hot_shape* s, size_t i, size_t was_i, char* at) {
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    const bool of_union = s->kind == DZ_UNION;
    char text[1024];
    for (size_t j = i; m->pass == DZ_LOOKS && j < s->part_count; j++) {
        const dz_hot_part* p = &s->parts[j];
        if (p->type[0] == 0) {
            if (of_union) { break; }
            continue;
        }
        if (p->make != NULL || dz_hot_match(s, j, was, false) != NULL) { continue; }
        const char* of = of_union ? s->parts[i - 1].name : "";
        snprintf(text, sizeof text, "`%s%s%s` now has `%s%s%s`, which has no default to start at", s->shown, of_union ? "." : "", of,
                 p->name, p->name[0] == 0 ? "" : ": ", p->shown);
        dz_hot_look_stuck(m, text);
        return;
    }
    for (size_t j = i; j < s->part_count; j++) {
        if (s->parts[j].type[0] == 0) {
            if (of_union) { break; }
            continue;
        }
        const dz_hot_part* o = dz_hot_match(s, j, was, false);
        if (o != NULL) { dz_hot_look(m, dz_hot_shape_of(m->new, s->parts[j].type), at + o->at); }
    }
    // What went, by the code that made it. It is empty after, as what is dropped is.
    for (size_t j = was_i; m->pass == DZ_DROPS && j < was->part_count; j++) {
        const dz_hot_part* o = &was->parts[j];
        if (o->type[0] == 0) {
            if (of_union) { break; }
            continue;
        }
        if (dz_hot_match(was, j, s, false) != NULL) { continue; }
        const dz_hot_shape* t = dz_hot_shape_of(m->old, o->type);
        if (t == NULL || t->drop == NULL) { continue; }
        t->drop(at + o->at);
        memset(at + o->at, 0, t->size);
    }
}

// The value at `at`, an `s` as the old code has it, and all it holds that has changed: whether it can be
// written anew, or its end to what of it is gone (`m->pass`).
static void dz_hot_look(dz_hot_move* m, const dz_hot_shape* s, char* at) {
    if (s == NULL || m->stuck || !dz_hot_pair_of(m, s)->changed) { return; }
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    char text[1024];
    switch (s->kind) {
    case DZ_ARRAY: {
        const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[0].type);
        const size_t old_size = dz_hot_pair_of(m, t)->was->size;
        for (size_t i = 0; i < s->count; i++) { dz_hot_look(m, t, at + i * old_size); }
        break;
    }
    case DZ_OPTIONAL:
        if (dz_hot_has(was, at)) { dz_hot_look(m, dz_hot_shape_of(m->new, s->parts[0].type), at + was->parts[0].at); }
        break;
    case DZ_ENUM: {
        uint64_t n;
        const size_t v = dz_hot_enum_of(was, at, &n);
        if (m->pass == DZ_LOOKS && v < was->part_count && dz_hot_marker(s, was->parts[v].name) == NULL) {
            snprintf(text, sizeof text, "`%s` no longer has `%s`", s->shown, was->parts[v].name);
            dz_hot_look_stuck(m, text);
        }
        break;
    }
    case DZ_UNION: {
        const size_t v = dz_hot_union_of(was, at);
        const dz_hot_part* now = dz_hot_marker(s, was->parts[v].name);
        if (now == NULL) {
            snprintf(text, sizeof text, "`%s` no longer has `%s`", s->shown, was->parts[v].name);
            dz_hot_look_stuck(m, text);
            break;
        }
        dz_hot_look_parts(m, s, (size_t)(now - s->parts) + 1, v + 1, at);
        break;
    }
    case DZ_FUNCTION: {
        dz_hot_any f;
        memcpy(&f, at, sizeof f);
        const dz_hot_fn* known = dz_hot_known_fn(m, f);
        if (m->pass == DZ_LOOKS && known != NULL && dz_hot_fn_now(m, known, s->fixed) == NULL) {
            snprintf(text, sizeof text, "what a `%s` is lent has changed, and one that is kept is no longer used as a value", s->shown);
            dz_hot_look_stuck(m, text);
        }
        break;
    }
    case DZ_KEEPER: {
        const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[s->part_count - 1].type);
        dz_hot_how how = {m, t};
        s->look(at, dz_hot_pair_of(m, t)->was->size, &how);
        break;
    }
    default: dz_hot_look_parts(m, s, 0, 0, at); break;
    }
}

// `dz_hot_look` at each static that has changed, and at the state.
static void dz_hot_look_at_all(dz_hot_move* m, int pass, char* state) {
    m->pass = pass;
    const dz_hot_shape* statics = dz_hot_shape_of(m->new, "~statics");
    for (size_t i = 0; statics != NULL && dz_hot_pair_of(m, statics)->met && i < statics->part_count; i++) {
        const dz_hot_shape* t = dz_hot_changed_part(m, statics, i);
        if (t != NULL) { dz_hot_look(m, t, (char*)*dz_hot_static_of(m->old, statics->parts[i].name)->at); }
    }
    dz_hot_look(m, dz_hot_shape_of(m->new, m->new->state), state);
}

// Whether each value there is can be written anew.
static bool dz_hot_looks_good(dz_hot_move* m, char* state, char* why, size_t room) {
    char notes[4200];
    snprintf(notes, sizeof notes, "%s", why);
    m->why = why;
    m->room = room;
    dz_hot_look_at_all(m, DZ_LOOKS, state);
    for (size_t i = 0; i < m->block_room && !m->stuck; i++) {
        const dz_hot_block* b = &m->blocks[i];
        if (b->at == NULL) { continue; }
        // An `RcHeader` begins with its two counts, and the `Rc`s together have one share of the second.
        const size_t* counts = (const size_t*)(const void*)b->at;
        if (counts[0] == b->strong && counts[1] == b->weak + (counts[0] != 0)) { continue; }
        char how[2048];
        snprintf(how, sizeof how, "`%s` has changed", b->shown);
        for (size_t j = 0; j < m->new->shape_count; j++) {
            if (dz_hot_same(m->new->shapes[j].shown, b->shown) && dz_hot_pair_of(m, &m->new->shapes[j])->changed) {
                dz_hot_changed_how(m, &m->new->shapes[j], how, sizeof how);
                break;
            }
        }
        snprintf(why, room, "%s, and an `Rc` shares one with what `dz dev` cannot find: a thread, or a library", how);
        m->stuck = true;
    }
    return !m->stuck;
}

// The parts of `s` from `i` on, to the next variant's.
static void dz_hot_convert_parts(dz_hot_move* m, const dz_hot_shape* s, size_t i, char* from, char* to) {
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    for (; i < s->part_count; i++) {
        const dz_hot_part* p = &s->parts[i];
        if (p->type[0] == 0) {
            if (s->kind == DZ_UNION) { break; }
            continue;
        }
        const dz_hot_part* o = dz_hot_match(s, i, was, false);
        if (o != NULL) {
            dz_hot_convert(m, dz_hot_shape_of(m->new, p->type), from + o->at, to + p->at);
        } else if (p->make != NULL) {
            p->make(to + p->at);
        }
    }
}

// The value at `from`, as the old code has an `s`, at `to`, as the new one does.
static void dz_hot_convert(dz_hot_move* m, const dz_hot_shape* s, char* from, char* to) {
    const dz_hot_pair* pair = dz_hot_pair_of(m, s);
    const dz_hot_shape* was = pair->was;
    if (!pair->changed) {
        memcpy(to, from, s->size);
        return;
    }
    memset(to, 0, s->size);
    switch (s->kind) {
    case DZ_ARRAY: {
        const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[0].type);
        const size_t old_size = dz_hot_pair_of(m, t)->was->size;
        for (size_t i = 0; i < s->count; i++) { dz_hot_convert(m, t, from + i * old_size, to + i * t->size); }
        break;
    }
    case DZ_OPTIONAL: {
        if (!dz_hot_has(was, from)) { break; }
        const bool yes = true;
        const uint32_t one = 1;
        memcpy(to + s->parts[1].at, s->count == 1 ? (const void*)&yes : (const void*)&one, s->count == 1 ? 1 : sizeof one);
        dz_hot_convert(m, dz_hot_shape_of(m->new, s->parts[0].type), from + was->parts[0].at, to + s->parts[0].at);
        break;
    }
    case DZ_ENUM: {
        uint64_t n;
        const size_t v = dz_hot_enum_of(was, from, &n);
        if (v < was->part_count) { n = dz_hot_marker(s, was->parts[v].name)->at; }
        memcpy(to, &n, s->count);
        break;
    }
    case DZ_UNION: {
        const dz_hot_part* now = dz_hot_marker(s, was->parts[dz_hot_union_of(was, from)].name);
        const uint32_t tag = (uint32_t)now->at;
        memcpy(to, &tag, sizeof tag);
        dz_hot_convert_parts(m, s, (size_t)(now - s->parts) + 1, from, to);
        break;
    }
    case DZ_FUNCTION: {
        // Code there was goes on with its own, so the address changes here alone. One not found is C's.
        dz_hot_any f;
        memcpy(&f, from, sizeof f);
        const dz_hot_fn* known = dz_hot_known_fn(m, f);
        if (known != NULL) { f = dz_hot_fn_now(m, known, s->fixed)->here; }
        memcpy(to, &f, sizeof f);
        break;
    }
    case DZ_KEEPER: {
        memcpy(to, from, s->size);
        const dz_hot_shape* t = dz_hot_shape_of(m->new, s->parts[s->part_count - 1].type);
        const dz_hot_shape* t_was = dz_hot_pair_of(m, t)->was;
        dz_hot_how how = {m, t};
        s->items(to, t_was->size, t_was->align, &how);
        break;
    }
    default: dz_hot_convert_parts(m, s, 0, from, to); break;
    }
}

// A part `name` that `s` has and `was` does not, or the other way, in words for who reads `dz dev`.
static void dz_hot_note(char* notes, size_t room, const char* text) {
    const size_t n = strlen(notes);
    snprintf(notes + n, room - n, "%s%s", n == 0 ? "" : "; ", text);
}

static void dz_hot_notes_of(const dz_hot_shape* s, const dz_hot_shape* was, char* notes, size_t room) {
    char text[1024];
    if (s->kind != DZ_STRUCT && s->kind != DZ_UNION) { return; }
    for (size_t i = 0; i < s->part_count; i++) {
        const dz_hot_part* p = &s->parts[i];
        // Not an arena of the compiler's own, whose name has a space.
        if (p->type[0] == 0 || strchr(p->name, ' ') != NULL || dz_hot_match(s, i, was, false) != NULL) { continue; }
        if (s->kind == DZ_UNION && dz_hot_marker(was, s->parts[dz_hot_variant_of(s, i)].name) == NULL) { continue; }
        const dz_hot_part* o = dz_hot_match(s, i, was, true);
        if (o != NULL) {
            snprintf(text, sizeof text, "`%s.%s` was `%s` and is `%s`, so it starts at its default", s->shown, p->name, o->shown, p->shown);
        } else {
            snprintf(text, sizeof text, "`%s.%s` is new and starts at its default", s->shown, p->name);
        }
        dz_hot_note(notes, room, text);
    }
    for (size_t i = 0; i < was->part_count; i++) {
        const dz_hot_part* o = &was->parts[i];
        if (o->type[0] == 0 || strchr(o->name, ' ') != NULL || dz_hot_match(was, i, s, true) != NULL) { continue; }
        snprintf(text, sizeof text, "`%s.%s` is gone", s->shown, o->name);
        dz_hot_note(notes, room, text);
    }
}

// Whether what `old` made can be the new code's, with `m` made ready to move the state. `why` says what
// cannot be if not, and what the state loses or gains if so.
static bool dz_hot_plan(dz_hot_move* m, const dz_hot_code* old, const dz_hot_code* new, char* why, size_t room) {
    m->old = old;
    m->new = new;
    m->pairs = (dz_hot_pair*)calloc(new->shape_count, sizeof *m->pairs);
    if (m->pairs == NULL) { dz_panic("no memory left to reload the program in"); }
    why[0] = 0;
    const dz_hot_shape* state = dz_hot_shape_of(new, new->state);
    const dz_hot_shape* statics = dz_hot_shape_of(new, "~statics");
    if (state != NULL) { dz_hot_meet(m, state); }
    if (statics != NULL) { dz_hot_meet(m, statics); }
    for (bool more = true; more;) {
        more = false;
        for (size_t i = 0; i < new->shape_count; i++) {
            const dz_hot_shape* s = &new->shapes[i];
            if (!m->pairs[i].met || m->pairs[i].changed) { continue; }
            for (size_t j = 0; j < s->part_count; j++) {
                if (dz_hot_changed_part(m, s, j) != NULL) {
                    m->pairs[i].changed = more = true;
                    break;
                }
            }
        }
    }
    // The statics first: what else is wrong is often behind one.
    if (statics != NULL && dz_hot_pair_of(m, statics)->changed && dz_hot_stuck(m, statics, why, room)) { return false; }
    for (size_t i = 0; i < new->shape_count; i++) {
        if (m->pairs[i].met && m->pairs[i].changed && dz_hot_stuck(m, &new->shapes[i], why, room)) { return false; }
    }
    // A type that changed and that no row led to is somewhere the rows do not say: never go on with it.
    for (size_t i = 0; i < new->type_count; i++) {
        const dz_hot_type* t = &new->types[i];
        const char* was = dz_hot_says(old, t->name);
        if (was == NULL || dz_hot_same(was, t->is)) { continue; }
        const dz_hot_shape* s = dz_hot_shape_of(new, t->name);
        if (s == NULL || !dz_hot_pair_of(m, s)->met || !dz_hot_pair_of(m, s)->changed) {
            dz_hot_differs(was, t->is, why, room, t->shown);
            return false;
        }
    }
    for (size_t i = 0; i < new->shape_count; i++) {
        if (m->pairs[i].met && m->pairs[i].was->is != new->shapes[i].is) {
            dz_hot_notes_of(&new->shapes[i], m->pairs[i].was, why, room);
        }
    }
    return true;
}

// Whether `new` has a room of its own for the static `name`, whose type is not what it was.
static bool dz_hot_static_moves(dz_hot_move* m, const char* name) {
    const dz_hot_shape* s = m->new == NULL ? NULL : dz_hot_shape_of(m->new, "~statics");
    if (s == NULL || !dz_hot_pair_of(m, s)->met) { return false; }
    for (size_t i = 0; i < s->part_count; i++) {
        if (dz_hot_same(s->parts[i].name, name)) { return dz_hot_changed_part(m, s, i) != NULL; }
    }
    return false;
}

// Each static that has changed, in its new room.
static void dz_hot_reshape_statics(dz_hot_move* m) {
    const dz_hot_shape* s = m->new == NULL ? NULL : dz_hot_shape_of(m->new, "~statics");
    if (s == NULL || !dz_hot_pair_of(m, s)->met) { return; }
    for (size_t i = 0; i < s->part_count; i++) {
        const dz_hot_shape* t = dz_hot_changed_part(m, s, i);
        if (t == NULL) { continue; }
        const char* name = s->parts[i].name;
        dz_hot_convert(m, t, (char*)*dz_hot_static_of(m->old, name)->at, (char*)*dz_hot_static_of(m->new, name)->at);
    }
}

// The state at `at`, as the new code has it, in the same place.
static void dz_hot_reshape(dz_hot_move* m, char* at) {
    const dz_hot_shape* s = m->new == NULL ? NULL : dz_hot_shape_of(m->new, m->new->state);
    if (s == NULL || !dz_hot_pair_of(m, s)->changed) { return; }
    char* made = (char*)calloc(1, s->size + DZ_HOT_ALIGN);
    if (made == NULL) { dz_panic("no memory left to reload the program in"); }
    char* to = made + (DZ_HOT_ALIGN - (uintptr_t)made % DZ_HOT_ALIGN) % DZ_HOT_ALIGN;
    dz_hot_convert(m, s, at, to);
    memcpy(at, to, s->size);
    free(made);
}
#endif
