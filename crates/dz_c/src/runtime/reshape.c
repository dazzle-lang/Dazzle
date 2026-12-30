// The program's state in new code where one of its types has changed (`dz dev`, spec §17.6, T-1583;
// `shape.rs` says what the compiler writes for it). The old code's rows and the new code's are put side by
// side, from the state down, and matched by name. First what is to be done is found, with nothing
// touched: a change that cannot be made starts the program again, and says why. Then the state is written
// anew, a field at a time: what a type kept is copied, what is new gets its default, and what is gone is
// dropped by the code that had it.
#if defined(DZ_SWAP)
enum { DZ_PLAIN, DZ_HELD, DZ_STRUCT, DZ_RIGID, DZ_TUPLE, DZ_ARRAY, DZ_OPTIONAL, DZ_UNION, DZ_ENUM, DZ_KEEPER, DZ_FUNCTION };

// A type both have. `changed` is itself another, or holds one that is.
typedef struct dz_hot_pair { const dz_hot_shape* was; bool met, changed, seen; } dz_hot_pair;

struct dz_hot_move {
    const dz_hot_code* old;
    const dz_hot_code* new;
    // One for each of the new code's rows.
    dz_hot_pair* pairs;
};
typedef struct dz_hot_move dz_hot_move;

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

// Why a value of the changed type `s` cannot be written as the new code has it; false where it can.
static bool dz_hot_stuck(dz_hot_move* m, const dz_hot_shape* s, char* why, size_t room) {
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    char how[2048], who[512];
    dz_hot_changed_how(m, s, how, sizeof how);
    if (dz_hot_same(s->name, "~statics")) {
        for (size_t i = 0; i < s->part_count; i++) {
            const dz_hot_shape* t = dz_hot_changed_part(m, s, i);
            if (t == NULL) { continue; }
            dz_hot_changed_how(m, t, how, sizeof how);
            snprintf(why, room, "%s, and the static `%s` holds one", how, s->parts[i].name);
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
    if (s->kind == DZ_FUNCTION) {
        // Any there has been may be the one that is kept.
        for (size_t c = 0; c < dz_hot_count; c++) {
            for (size_t i = 0; i < dz_hot_codes[c]->fn_count; i++) {
                const dz_hot_fn* f = &dz_hot_codes[c]->fns[i];
                if (!dz_hot_fn_is(f, s->fixed) || dz_hot_fn_now(m, f, s->fixed) != NULL) { continue; }
                snprintf(why, room, "what a `%s` is lent has changed, and one that may be kept is no longer used as a value", s->shown);
                return true;
            }
        }
        return false;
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
    if (s->kind == DZ_UNION || s->kind == DZ_ENUM) {
        // There may be one of it.
        for (size_t i = 0; i < was->part_count; i++) {
            if (was->parts[i].type[0] == 0 && dz_hot_marker(s, was->parts[i].name) == NULL) {
                snprintf(why, room, "`%s` no longer has `%s`", s->shown, was->parts[i].name);
                return true;
            }
        }
    }
    for (size_t i = 0; i < s->part_count; i++) {
        const dz_hot_part* p = &s->parts[i];
        if (p->type[0] == 0) { continue; }
        if (dz_hot_match(s, i, was, false) == NULL) {
            // A variant that nothing is of yet needs nothing.
            const size_t v = dz_hot_variant_of(s, i);
            if (s->kind == DZ_UNION && dz_hot_marker(was, s->parts[v].name) == NULL) { continue; }
            if (p->make != NULL) { continue; }
            snprintf(why, room, "`%s` now has `%s: %s`, which has no default to start at", s->shown, p->name, p->shown);
            return true;
        }
        const dz_hot_shape* t = dz_hot_shape_of(m->new, p->type);
        if (t != NULL && t->kind == DZ_HELD && t->count != 0) {
            snprintf(why, room, "%s, and holds a C++ `%s`, which stays where it is", how, t->shown);
            return true;
        }
    }
    return false;
}

static void dz_hot_convert(dz_hot_move* m, const dz_hot_shape* s, char* from, char* to);

typedef struct dz_hot_how { dz_hot_move* move; const dz_hot_shape* of; } dz_hot_how;

void dz_native_reshape_value(void* how, uint8_t* from, uint8_t* to) {
    const dz_hot_how* h = (const dz_hot_how*)how;
    dz_hot_convert(h->move, h->of, (char*)from, (char*)to);
}

// The parts of `s` from `i` on, to the next variant's.
static void dz_hot_convert_parts(dz_hot_move* m, const dz_hot_shape* s, size_t i, size_t was_i, char* from, char* to) {
    const dz_hot_shape* was = dz_hot_pair_of(m, s)->was;
    const bool of_union = s->kind == DZ_UNION;
    for (; i < s->part_count; i++) {
        const dz_hot_part* p = &s->parts[i];
        if (p->type[0] == 0) {
            if (of_union) { break; }
            continue;
        }
        const dz_hot_part* o = dz_hot_match(s, i, was, false);
        if (o != NULL) {
            dz_hot_convert(m, dz_hot_shape_of(m->new, p->type), from + o->at, to + p->at);
        } else if (p->make != NULL) {
            p->make(to + p->at);
        }
    }
    // What went, by the code that made it.
    for (i = was_i; i < was->part_count; i++) {
        const dz_hot_part* o = &was->parts[i];
        if (o->type[0] == 0) {
            if (of_union) { break; }
            continue;
        }
        if (dz_hot_match(was, i, s, false) != NULL) { continue; }
        const dz_hot_shape* t = dz_hot_shape_of(m->old, o->type);
        if (t != NULL && t->drop != NULL) { t->drop(from + o->at); }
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
        // The flag is a number of its own size, and only its being zero is said.
        bool has = false;
        for (size_t i = 0; i < was->count; i++) { has = has || from[was->parts[1].at + i] != 0; }
        if (!has) { break; }
        const bool yes = true;
        const uint32_t one = 1;
        memcpy(to + s->parts[1].at, s->count == 1 ? (const void*)&yes : (const void*)&one, s->count == 1 ? 1 : sizeof one);
        dz_hot_convert(m, dz_hot_shape_of(m->new, s->parts[0].type), from + was->parts[0].at, to + s->parts[0].at);
        break;
    }
    case DZ_ENUM: {
        uint64_t n = 0;
        memcpy(&n, from, was->count);
        const uint64_t mask = was->count >= sizeof n ? ~UINT64_C(0) : (UINT64_C(1) << (8 * was->count)) - 1;
        for (size_t i = 0; i < was->part_count; i++) {
            if ((was->parts[i].at & mask) == n) {
                n = dz_hot_marker(s, was->parts[i].name)->at;
                break;
            }
        }
        memcpy(to, &n, s->count);
        break;
    }
    case DZ_UNION: {
        uint32_t tag;
        memcpy(&tag, from, sizeof tag);
        size_t v = 0;
        while (v < was->part_count && !(was->parts[v].type[0] == 0 && was->parts[v].at == tag)) { v++; }
        if (v == was->part_count) { dz_panic("a union with no variant that `dz dev` knows"); }
        const dz_hot_part* now = dz_hot_marker(s, was->parts[v].name);
        tag = (uint32_t)now->at;
        memcpy(to, &tag, sizeof tag);
        dz_hot_convert_parts(m, s, (size_t)(now - s->parts) + 1, v + 1, from, to);
        break;
    }
    case DZ_FUNCTION: {
        // Code there was goes on with its own, so the address changes here alone. One not found is C's.
        dz_hot_any f;
        memcpy(&f, from, sizeof f);
        for (size_t c = 0; f != NULL && c < dz_hot_count; c++) {
            for (size_t i = 0; i < dz_hot_codes[c]->fn_count; i++) {
                const dz_hot_fn* one = &dz_hot_codes[c]->fns[i];
                if (one->here != f || !dz_hot_fn_is(one, s->fixed)) { continue; }
                f = dz_hot_fn_now(m, one, s->fixed)->here;
                c = dz_hot_count - 1;
                break;
            }
        }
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
    default: dz_hot_convert_parts(m, s, 0, 0, from, to); break;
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
