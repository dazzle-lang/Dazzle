// --- the natives of `std` (spec §7.2, §16.4) ------------------------------------------

static void dz_write_stream(int32_t which, const char* p, size_t n) {
    FILE* f = which == 1 ? stderr : stdout;
#if defined(_WIN32)
    // A console is written in UTF-16, which shows every character whatever its code page, as
    // the C++ runtime's. Whether each stream is one is asked once: -1 not yet, 0 no, 1 yes.
    // Redirected to a file or a pipe it is not, and the bytes are written as they are.
    static int is_console[2] = {-1, -1};
    const int i = which == 1 ? 1 : 0;
    HANDLE h = GetStdHandle(i == 0 ? STD_OUTPUT_HANDLE : STD_ERROR_HANDLE);
    if (is_console[i] < 0) {
        DWORD mode = 0;
        is_console[i] = (h != INVALID_HANDLE_VALUE && h != NULL && GetConsoleMode(h, &mode)) ? 1 : 0;
    }
    if (is_console[i] == 1 && n > 0 && n < 0x7FFFFFFF) {
        wchar_t small[512];
        const int wide = MultiByteToWideChar(CP_UTF8, 0, p, (int)n, NULL, 0);
        wchar_t* w = (size_t)wide <= sizeof small / sizeof small[0]
            ? small : (wchar_t*)malloc((size_t)wide * sizeof(wchar_t));
        if (w != NULL && wide > 0) {
            MultiByteToWideChar(CP_UTF8, 0, p, (int)n, w, wide);
            // Anything C code put in the same stream's buffer goes first, to keep the order.
            fflush(f);
            DWORD written = 0;
            WriteConsoleW(h, w, (DWORD)wide, &written, NULL);
            if (w != small) { free(w); }
            return;
        }
        if (w != NULL && w != small) { free(w); }
    }
#endif
    if (n > 0) { fwrite(p, 1, n, f); }
#if defined(_WIN32)
    // Windows' C keeps what goes to a file or a pipe, standard error's too, which C elsewhere never does.
    if (which == 1) { fflush(f); }
#endif
}

#ifdef DZ_WIN_MATH
// Windows' own mathematics (`dz_rt.h`): each is found the first time it is called, by whichever
// thread that is, and found again to the same address if two are there at once. No `volatile`: GCC keeps such
// a variable, and the function it starts as, in every program, and compiles all fourteen in every release link
// (T-1579).
static void (*dz_win_math(const char* name))(void) {
    HMODULE lib = LoadLibraryA("ucrtbase.dll");
    if (lib == NULL) { lib = LoadLibraryA("msvcrt.dll"); }
    return (void (*)(void))GetProcAddress(lib, name);
}
#define DZ_WIN_CALL(t, f, params, args) \
    static t dz_first_##f params; \
    static t (*dz_at_##f) params = dz_first_##f; \
    static t dz_first_##f params { \
        t (*const found) params = (t (*) params)dz_win_math(#f); \
        __atomic_store_n(&dz_at_##f, found, __ATOMIC_RELAXED); \
        return found args; \
    } \
    t dz_win_##f params; \
    t dz_win_##f params { return __atomic_load_n(&dz_at_##f, __ATOMIC_RELAXED) args; }
#define DZ_WIN_MATH_1(m) DZ_WIN_CALL(double, m, (double x), (x)) DZ_WIN_CALL(float, m##f, (float x), (x))
#define DZ_WIN_MATH_2(m) \
    DZ_WIN_CALL(double, m, (double x, double y), (x, y)) DZ_WIN_CALL(float, m##f, (float x, float y), (x, y))
DZ_WIN_MATH_1(exp) DZ_WIN_MATH_1(log) DZ_WIN_MATH_1(sin) DZ_WIN_MATH_1(cos)
DZ_WIN_MATH_2(pow) DZ_WIN_MATH_2(atan2) DZ_WIN_MATH_2(fmod)
#endif

void dz_native_stream_write(int32_t which, dz_str text) {
    if (which != 0) { fflush(stdout); }
    dz_write_stream(which, (const char*)text.ptr, text.len);
}

size_t dz_native_process_arg_count(void) { return g_arg_count; }
dz_str dz_native_process_arg(size_t index) { return g_args[index]; }
dz_str dz_native_cstr_text(const char* s) { return s == NULL ? dz_str_of("", 0) : dz_str_of(s, strlen(s)); }

// `[]u8` as the program's file spells it: the same tag and members, so the same type across
// the two files (C11 6.2.7).
struct sl_u8 { uint8_t* ptr; size_t len; };

#define DZ_PUT(ch) do { if (n < cap) { buf[n++] = (ch); } } while (0)

// `value` as `{}` writes it: plain decimal, no exponent, no point when it is whole.
static size_t dz_shortest_fixed(double value, bool single, char* buf, size_t cap) {
    size_t n = 0;
    if (signbit(value)) { DZ_PUT('-'); }
    if (value == 0) {
        DZ_PUT('0');
        return n;
    }
    char room[2 * DZ_DIGITS];
    const char* digits = room;
    int exponent = 0;
    const size_t count = dz_shortest_digits(value < 0 ? -value : value, single, room, &digits, &exponent);
    const long point = (long)exponent + 1;
    // The numbers a program shows: every copy is of a fixed length, which is a couple of moves, and
    // what it writes past the digits is written over or left out. There are zeros after the digits
    // in `room`, so a whole number's own need no loop.
    if (cap >= 2 * DZ_DIGITS && point > -8 && point <= DZ_DIGITS - 4) {
        if (point <= 0) {
            memcpy(buf + n, "0.00000000", 10);
            n += 2 + (size_t)-point;
            memcpy(buf + n, digits, DZ_DIGITS);
            return n + count;
        }
        memcpy(buf + n, digits, DZ_DIGITS);
        n += (size_t)point;
        if ((size_t)point >= count) { return n; }
        buf[n++] = '.';
        memcpy(buf + n, digits + point, DZ_DIGITS);
        return n + count - (size_t)point;
    }
    if (point <= 0) {
        DZ_PUT('0');
        DZ_PUT('.');
        for (long i = 0; i < -point; ++i) { DZ_PUT('0'); }
        for (size_t i = 0; i < count; ++i) { DZ_PUT(digits[i]); }
    } else if ((size_t)point >= count) {
        for (size_t i = 0; i < count; ++i) { DZ_PUT(digits[i]); }
        for (long i = (long)count; i < point; ++i) { DZ_PUT('0'); }
    } else {
        for (long i = 0; i < point; ++i) { DZ_PUT(digits[i]); }
        DZ_PUT('.');
        for (size_t i = (size_t)point; i < count; ++i) { DZ_PUT(digits[i]); }
    }
    return n;
}

#undef DZ_PUT

// glibc's `strtod` and Apple's give the nearest double always; every other is checked (`files.c`).
#if !defined(__GLIBC__) && !defined(__APPLE__)
#define DZ_STRTOD_MISSES
#endif

#ifdef DZ_STRTOD_MISSES
// `%.*f` as glibc and Windows' Universal CRT print it: the double's exact decimal value,
// rounded half to even. TCC links Windows' own `msvcrt.dll`, whose `printf` gives 17
// significant digits then zeros and rounds an exact half away from zero ("{:.0}" of 2.5
// was 3). `value` is m·2^e: its integer part is m·2^e or m >> -e, and a fraction of k bits,
// f/2^k, is f·5^k/10^k, so its k decimal digits are f·5^k's. Numbers in base 10^9, lowest
// limb first. Into `buf` as `snprintf` writes, `cap` - 1 characters at most.
typedef struct { uint32_t limb[90]; int len; } dz_big;  // 10^810 > 2^1074 · 5^1074 / 10^1074

static void dz_big_mul(dz_big* b, uint32_t by) {
    uint64_t carry = 0;
    for (int i = 0; i < b->len; ++i) {
        const uint64_t t = (uint64_t)b->limb[i] * by + carry;
        b->limb[i] = (uint32_t)(t % 1000000000u);
        carry = t / 1000000000u;
    }
    while (carry != 0) {
        b->limb[b->len++] = (uint32_t)(carry % 1000000000u);
        carry /= 1000000000u;
    }
}

static dz_big dz_big_of(uint64_t v) {
    dz_big b = {{0}, 0};
    while (v != 0) {
        b.limb[b.len++] = (uint32_t)(v % 1000000000u);
        v /= 1000000000u;
    }
    return b;
}

// Its decimal digits into `out`, at least `width` of them, zeros in front; how many.
static size_t dz_big_digits(const dz_big* b, size_t width, char* out) {
    char tmp[810];
    size_t n = 0;
    for (int i = 0; i < b->len; ++i) {
        uint32_t limb = b->limb[i];
        for (int d = 0; d < 9; ++d) {
            tmp[n++] = (char)('0' + limb % 10);
            limb /= 10;
        }
    }
    while (n > 0 && tmp[n - 1] == '0') { --n; }
    // The zeros in front go straight to `out`: a fraction of 2^-1074 has 1074 digits.
    const size_t zeros = n < width ? width - n : 0;
    memset(out, '0', zeros);
    for (size_t i = 0; i < n; ++i) { out[zeros + i] = tmp[n - 1 - i]; }
    return zeros + n;
}

// A double as m·2^e, its sign apart.
static void dz_double_parts(double value, uint64_t* m, int* e) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    const int biased = (int)((bits >> 52) & 0x7ff);
    *m = (bits & 0xfffffffffffffull) | (biased ? 1ull << 52 : 0);
    *e = (biased ? biased : 1) - 1075;
}

// m·2^e, `m` below 2^55 and `e` from -1076.
static size_t dz_exact_parts(bool negative, uint64_t m, int e, int32_t precision, char* buf, size_t cap) {
    // The integer part's digits, then the fraction's, with one in front for a carry.
    char* digits = (char*)malloc(820 + 1080 + (size_t)precision);
    if (digits == NULL) { abort(); }
    char* whole = digits + 1;
    size_t nwhole, nfrac = 0;
    char* frac = digits + 1 + 820;
    if (e >= 0) {
        dz_big b = dz_big_of(m);
        for (int i = 0; i < e; i += 29) { dz_big_mul(&b, 1u << (e - i < 29 ? e - i : 29)); }
        nwhole = dz_big_digits(&b, 1, whole);
    } else {
        const int k = -e;
        const uint64_t ip = k < 64 ? m >> k : 0;
        const uint64_t f = k < 64 ? m & ((1ull << k) - 1) : m;
        dz_big w = dz_big_of(ip);
        nwhole = dz_big_digits(&w, 1, whole);
        dz_big b = dz_big_of(f);
        for (int i = 0; i < k; i += 13) { dz_big_mul(&b, k - i < 13 ? (uint32_t)pow(5, k - i) : 1220703125u); }
        nfrac = dz_big_digits(&b, (size_t)k, frac);
    }
    const size_t keep = (size_t)precision;
    if (nfrac > keep) {
        // Rounded half to even: up past half, or at exactly half when the last kept is odd.
        bool up = frac[keep] > '5';
        if (frac[keep] == '5') {
            bool more = false;
            for (size_t i = keep + 1; i < nfrac; ++i) { more = more || frac[i] != '0'; }
            const char last = keep > 0 ? frac[keep - 1] : whole[nwhole - 1];
            up = more || ((last - '0') & 1);
        }
        nfrac = keep;
        if (up) {
            size_t i = nfrac;
            bool carry = true;
            while (carry && i > 0) {
                if (frac[--i] == '9') { frac[i] = '0'; } else { frac[i]++; carry = false; }
            }
            for (size_t j = nwhole; carry && j > 0;) {
                if (whole[--j] == '9') { whole[j] = '0'; } else { whole[j]++; carry = false; }
            }
            if (carry) { *--whole = '1'; ++nwhole; }
        }
    }
    while (nfrac < keep) { frac[nfrac++] = '0'; }
    size_t n = 0;
    const size_t room = cap - 1;
#define DZ_PUT(c) do { if (n < room) { buf[n] = (c); } ++n; } while (0)
    if (negative) { DZ_PUT('-'); }
    for (size_t i = 0; i < nwhole; ++i) { DZ_PUT(whole[i]); }
    if (keep > 0) { DZ_PUT('.'); }
    for (size_t i = 0; i < keep; ++i) { DZ_PUT(frac[i]); }
#undef DZ_PUT
    free(digits);
    buf[n < room ? n : room] = '\0';
    return n < room ? n : room;
}

#if defined(__TINYC__) && defined(_WIN32)
static size_t dz_exact_fixed(double value, int32_t precision, char* buf, size_t cap) {
    uint64_t m;
    int e;
    dz_double_parts(value, &m, &e);
    return dz_exact_parts(signbit(value) != 0, m, e, precision, buf, cap);
}
#endif
#endif

// `%.*f` for the numbers a program shows, a score or a frame's time, in a few multiplies (T-1464):
// whether it is one of them, and `*len` how many bytes. The value is m / 2^k with nothing lost, and
// while what is left of the fraction, below 2^k, times ten fits a word, each digit after the point
// is exact: the rounding, half to even, is the same as `snprintf`'s.
static bool dz_fixed_fast(double value, int32_t precision, char* buf, size_t cap, size_t* len) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    const int biased = (int)((bits >> 52) & 0x7ff);
    uint64_t m = bits & 0xfffffffffffffull;
    int k = 0;
    if (biased != 0) {
        m |= 1ull << 52;
        k = 1075 - biased;
        // An `f32` widened, or a number like 0.25, has zeros at the end to take off.
        while (k > 60 && (m & 1) == 0) { m >>= 1; --k; }
        // Below 1/256 with every bit used, or 2^63 and past it.
        if (k > 60 || k < -10) { return false; }
    } else if (m != 0) {
        return false;
    }
    if (precision > 24 || cap < 48) { return false; }
    uint64_t whole = k > 0 ? m >> k : m << -k;
    uint64_t rest = k > 0 ? m & ((1ull << k) - 1) : 0;
    char after[24];
    for (int32_t i = 0; i < precision; ++i) {
        rest *= 10;
        after[i] = (char)('0' + (k > 0 ? rest >> k : 0));
        rest = k > 0 ? rest & ((1ull << k) - 1) : 0;
    }
    if (k > 0) {
        const uint64_t half = 1ull << (k - 1);
        const bool odd = precision > 0 ? (after[precision - 1] & 1) != 0 : (whole & 1) != 0;
        bool up = rest > half || (rest == half && odd);
        for (int32_t i = precision; up && i > 0; --i) {
            if (after[i - 1] == '9') {
                after[i - 1] = '0';
            } else {
                ++after[i - 1];
                up = false;
            }
        }
        whole += up;
    }
    char before[20];
    size_t n = 0, at = sizeof before;
    do {
        before[--at] = (char)('0' + whole % 10);
        whole /= 10;
    } while (whole != 0);
    if (bits >> 63) { buf[n++] = '-'; }
    while (at < sizeof before) { buf[n++] = before[at++]; }
    if (precision > 0) {
        buf[n++] = '.';
        for (int32_t i = 0; i < precision; ++i) { buf[n++] = after[i]; }
    }
    *len = n;
    return true;
}

size_t dz_native_format_float(double value, int32_t precision, bool single, struct sl_u8 out) {
    if (out.len == 0) { return 0; }
    char* buf = (char*)out.ptr;
    const char* special = isnan(value) ? "NaN" : isinf(value) ? (value < 0 ? "-inf" : "inf") : NULL;
    if (special != NULL) {
        const size_t n = strlen(special) < out.len ? strlen(special) : out.len;
        memcpy(buf, special, n);
        return n;
    }
    if (precision < 0) { return dz_shortest_fixed(value, single, buf, out.len); }
    size_t len = 0;
    if (dz_fixed_fast(value, precision, buf, out.len, &len)) { return len; }
#if defined(__TINYC__) && defined(_WIN32)
    return dz_exact_fixed(value, precision, buf, out.len);
#else
    const int k = snprintf(buf, out.len, "%.*f", (int)precision, value);
    if (k < 0) { return 0; }
    size_t n = (size_t)k < out.len ? (size_t)k : out.len - 1;
    // C writes the point of its locale, `3,14` once a library has called `setlocale`.
    size_t at = 0;
    while (at < n && (buf[at] == '-' || (buf[at] >= '0' && buf[at] <= '9'))) { ++at; }
    if (at < n && buf[at] != '.') {
        size_t after = at;
        while (after < n && !(buf[after] >= '0' && buf[after] <= '9')) { ++after; }
        buf[at] = '.';
        memmove(buf + at + 1, buf + after, n - after);
        n -= after - at - 1;
    }
    return n;
#endif
}

// --- text and errors (spec §5.3, §9.1) --------------------------------------------

// Where `needle` first is in `hay` at or after `from`, or SIZE_MAX (T-1460). One byte is
// `memchr`'s. A longer one is looked for by its first and last bytes, 32 places at a time in a
// loop of a fixed length with no way out of it, which a C compiler does with vectors; only where
// some place has both is each compared.
size_t dz_native_text_find(dz_str hay, dz_str needle, size_t from) {
    if (needle.len == 0) { return from <= hay.len ? from : SIZE_MAX; }
    if (from > hay.len || needle.len > hay.len - from) { return SIZE_MAX; }
    if (needle.len == 1) {
#if !defined(__BYTE_ORDER__) || __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
        // The next comma or space is most often near, sooner found eight bytes at a time than
        // `memchr` gets going: the top bit of each byte that is it, and maybe of some after the
        // first, whose place is how many low bits there are below that one.
        const uint64_t ones = 0x0101010101010101ull, all = ones * needle.ptr[0];
        for (int i = 0; i < 4 && hay.len - from >= 8; ++i, from += 8) {
            uint64_t w;
            memcpy(&w, hay.ptr + from, 8);
            w ^= all;
            const uint64_t found = (w - ones) & ~w & (ones << 7);
            if (found != 0) { return from + (size_t)((((found - 1) & ones) * ones) >> 56) - 1; }
        }
#endif
        if (hay.len - from < 8) {
            for (; from < hay.len; ++from) {
                if (hay.ptr[from] == needle.ptr[0]) { return from; }
            }
            return SIZE_MAX;
        }
        const uint8_t* at = (const uint8_t*)memchr(hay.ptr + from, needle.ptr[0], hay.len - from);
        return at == NULL ? SIZE_MAX : (size_t)(at - hay.ptr);
    }
    const uint8_t* p = hay.ptr + from;
    const size_t last = needle.len - 1;
    const uint8_t a = needle.ptr[0], z = needle.ptr[last];
    // How many places it could start at.
    size_t left = hay.len - from - last;
    while (left != 0) {
        size_t n = left < 32 ? left : 32;
        uint8_t any = n < 32;
        if (n == 32) {
            for (size_t i = 0; i < 32; ++i) { any |= (uint8_t)((p[i] == a) & (p[i + last] == z)); }
        }
        for (size_t i = 0; any && i < n; ++i) {
            if (p[i] == a && p[i + last] == z && memcmp(p + i + 1, needle.ptr + 1, last) == 0) {
                return (size_t)(p - hay.ptr) + i;
            }
        }
        p += n;
        left -= n;
    }
    return SIZE_MAX;
}

#if !defined(DZ_SWAP)
const dz_SourceLocation dz_loc_none = { "", "", 0, 0 };
#endif

bool dz_utf8_valid(const uint8_t* p, size_t len) {
    static const uint32_t smallest[4] = {0, 0x80, 0x800, 0x10000};
    size_t i = 0;
    while (i < len) {
        uint8_t c = p[i];
        size_t n;
        uint32_t cp;
        if (c < 0x80) { i += 1; continue; }
        else if ((c & 0xE0) == 0xC0) { n = 1; cp = c & 0x1F; }
        else if ((c & 0xF0) == 0xE0) { n = 2; cp = c & 0x0F; }
        else if ((c & 0xF8) == 0xF0) { n = 3; cp = c & 0x07; }
        else { return false; }
        if (i + n >= len) { return false; }
        for (size_t k = 1; k <= n; ++k) {
            uint8_t d = p[i + k];
            if ((d & 0xC0) != 0x80) { return false; }
            cp = (cp << 6) | (d & 0x3F);
        }
        if (cp < smallest[n] || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) { return false; }
        i += n + 1;
    }
    return true;
}


