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
}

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

// The shortest digits that read back to `v` (positive and finite), the closest of them,
// and the exponent of the first, as the C++ runtime's `std::to_chars` gives them (D-0101).
// Burger and Dybvig's free-format algorithm ("Printing Floating-Point Numbers Quickly and
// Accurately", 1996) on fixed-size integers: exact, with no tables. It had been `snprintf`
// at each precision until `strtod` read the value back, ten times the instructions of
// `to_chars` (T-0341), and one digit longer than it at a power of two, where the numbers
// that read back reach further above the value than below and the shortest rounds up.
// Checked against `to_chars` on 100 million doubles and floats. A `float` (`single`)
// reads back as a `float`.
typedef struct { uint32_t w[48]; int n; } dz_bn;

static void dz_bn_set(dz_bn* a, uint64_t x) {
    a->w[0] = (uint32_t)x;
    a->w[1] = (uint32_t)(x >> 32);
    a->n = a->w[1] ? 2 : a->w[0] ? 1 : 0;
}

static void dz_bn_mul(dz_bn* a, uint32_t m) {
    uint64_t carry = 0;
    for (int i = 0; i < a->n; ++i) {
        const uint64_t t = (uint64_t)a->w[i] * m + carry;
        a->w[i] = (uint32_t)t;
        carry = t >> 32;
    }
    if (carry) { a->w[a->n++] = (uint32_t)carry; }
}

static void dz_bn_shl(dz_bn* a, int bits) {
    const int words = bits / 32, rest = bits % 32;
    if (a->n == 0) { return; }
    if (rest) {
        uint32_t carry = 0;
        for (int i = 0; i < a->n; ++i) {
            const uint32_t w = a->w[i];
            a->w[i] = (w << rest) | carry;
            carry = w >> (32 - rest);
        }
        if (carry) { a->w[a->n++] = carry; }
    }
    if (words) {
        for (int i = a->n - 1; i >= 0; --i) { a->w[i + words] = a->w[i]; }
        for (int i = 0; i < words; ++i) { a->w[i] = 0; }
        a->n += words;
    }
}

static void dz_bn_mul_pow10(dz_bn* a, int k) {
    for (; k >= 9; k -= 9) { dz_bn_mul(a, 1000000000u); }
    static const uint32_t small[9] = {1, 10, 100, 1000, 10000, 100000, 1000000, 10000000, 100000000};
    if (k > 0) { dz_bn_mul(a, small[k]); }
}

static int dz_bn_cmp(const dz_bn* a, const dz_bn* b) {
    if (a->n != b->n) { return a->n < b->n ? -1 : 1; }
    for (int i = a->n - 1; i >= 0; --i) {
        if (a->w[i] != b->w[i]) { return a->w[i] < b->w[i] ? -1 : 1; }
    }
    return 0;
}

// `a + b` against `c`.
static int dz_bn_cmp_sum(const dz_bn* a, const dz_bn* b, const dz_bn* c) {
    dz_bn s;
    const int n = a->n > b->n ? a->n : b->n;
    uint64_t carry = 0;
    for (int i = 0; i < n; ++i) {
        const uint64_t t = (uint64_t)(i < a->n ? a->w[i] : 0) + (i < b->n ? b->w[i] : 0) + carry;
        s.w[i] = (uint32_t)t;
        carry = t >> 32;
    }
    s.n = n;
    if (carry) { s.w[s.n++] = (uint32_t)carry; }
    return dz_bn_cmp(&s, c);
}

// `a -= b`, where `a >= b`.
static void dz_bn_sub(dz_bn* a, const dz_bn* b) {
    int64_t borrow = 0;
    for (int i = 0; i < a->n; ++i) {
        const int64_t t = (int64_t)a->w[i] - (i < b->n ? b->w[i] : 0) - borrow;
        a->w[i] = (uint32_t)t;
        borrow = t < 0;
    }
    while (a->n > 0 && a->w[a->n - 1] == 0) { --a->n; }
}

static uint64_t dz_bn_u64(const dz_bn* a) {
    return a->n == 0 ? 0 : a->n == 1 ? a->w[0] : ((uint64_t)a->w[1] << 32) | a->w[0];
}

// `c` as decimal digits, the exponent of the first after `k` places of fraction.
static size_t dz_integer_digits(uint64_t c, int k, char* digits, int* exponent) {
    char tmp[24];
    size_t n = 0;
    do {
        tmp[n++] = (char)('0' + c % 10);
        c /= 10;
    } while (c != 0);
    for (size_t i = 0; i < n; ++i) { digits[i] = tmp[n - 1 - i]; }
    *exponent = (int)n - 1 - k;
    while (n > 1 && digits[n - 1] == '0') { --n; }
    return n;
}

// The shortest digits by scaling, where that is exact; 0 where it cannot say. A whole
// number `c` below 2^53 (2^24 for a float) over `10^k`, `k` at most 22 (10 for a float), is
// read back correctly rounded by the one IEEE division `c / 10^k` (Clinger), so whether
// `c` reads back as `v` is a division away. For each `k` from 1, the `c` nearest `v * 10^k`
// and its neighbours are tried; the first `k` with one that reads back gives the fewest
// digits, as each `k` more is one digit more. Taken only while the values that read back as
// `v`, scaled, span less than 1 (`ulp * 10^k < 1`), so that at most one `c` reads back and
// it is the one the exact algorithm below picks: every `c` that could is among the five
// tried, `v * 10^k` being within 1 of its rounding. Past that, the exact algorithm decides.
// `json`'s numbers printed with no bignum at all: the C output had spent five times the C++
// output's `to_chars` on them (T-0341).
static size_t dz_shortest_scaled(double v, bool single, char* digits, int* exponent) {
    static const double pow10[23] = {1e0,  1e1,  1e2,  1e3,  1e4,  1e5,  1e6,  1e7,
                                     1e8,  1e9,  1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
                                     1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22};
    int e2;
    if (single) {
        const float x = (float)v;
        uint32_t bits;
        memcpy(&bits, &x, sizeof bits);
        const int biased = (int)((bits >> 23) & 0xff);
        e2 = biased ? biased - 150 : -149;
        for (int k = 1; k <= 10; ++k) {
            const float p = (float)pow10[k];
            if (ldexp(1.0, e2) * pow10[k] >= 1.0) { return 0; }
            const float m = x * p;
            if (!(m < 16777216.0f)) { return 0; }
            const float d = nearbyintf(m);
            for (int j = -2; j <= 2; ++j) {
                const float c = d + (float)j;
                if (c >= 0 && c <= 16777216.0f && c / p == x) { return dz_integer_digits((uint64_t)c, k, digits, exponent); }
            }
        }
        return 0;
    }
    uint64_t bits;
    memcpy(&bits, &v, sizeof bits);
    const int biased = (int)((bits >> 52) & 0x7ff);
    e2 = biased ? biased - 1075 : -1074;
    for (int k = 1; k <= 22; ++k) {
        if (ldexp(1.0, e2) * pow10[k] >= 1.0) { return 0; }
        const double m = v * pow10[k];
        if (!(m < 9007199254740992.0)) { return 0; }
        const double d = nearbyint(m);
        for (int j = -2; j <= 2; ++j) {
            const double c = d + (double)j;
            if (c >= 0 && c <= 9007199254740992.0 && c / pow10[k] == v) { return dz_integer_digits((uint64_t)c, k, digits, exponent); }
        }
    }
    return 0;
}

static size_t dz_shortest_digits(double v, bool single, char* digits, int* exponent) {
    // A whole number the format holds exactly, and every one below it: its own digits, since
    // any shorter decimal is a whole number at least 1 away, and the gap to the next value
    // is at most 1.
    if (v < (single ? 16777216.0 : 9007199254740992.0) && v == floor(v)) {
        return dz_integer_digits((uint64_t)v, 0, digits, exponent);
    }
    const size_t scaled = dz_shortest_scaled(v, single, digits, exponent);
    if (scaled != 0) { return scaled; }
    uint64_t f;
    int e, p, min_e;
    if (single) {
        const float x = (float)v;
        uint32_t bits;
        memcpy(&bits, &x, sizeof bits);
        const uint32_t biased = (bits >> 23) & 0xff, m = bits & 0x7fffff;
        f = biased ? (m | 0x800000u) : m;
        e = biased ? (int)biased - 150 : -149;
        p = 24;
        min_e = -149;
    } else {
        uint64_t bits;
        memcpy(&bits, &v, sizeof bits);
        const uint64_t biased = (bits >> 52) & 0x7ff, m = bits & 0xfffffffffffffull;
        f = biased ? (m | (1ull << 52)) : m;
        e = biased ? (int)biased - 1075 : -1074;
        p = 53;
        min_e = -1074;
    }
    // An even significand reads back from either bound, as reading rounds a tie to even.
    const bool even = (f & 1) == 0;
    const bool boundary = f == (1ull << (p - 1));
    dz_bn r, s, mp, mm;
    // v = r / s; the numbers that read back as v lie within (v - mm/s, v + mp/s).
    if (e >= 0) {
        dz_bn_set(&r, f);
        dz_bn_set(&mp, 1);
        dz_bn_shl(&mp, e);
        dz_bn_set(&mm, 1);
        dz_bn_shl(&mm, e);
        if (!boundary) {
            dz_bn_shl(&r, e + 1);
            dz_bn_set(&s, 2);
        } else {
            dz_bn_shl(&r, e + 2);
            dz_bn_set(&s, 4);
            dz_bn_shl(&mp, 1);
        }
    } else if (e == min_e || !boundary) {
        dz_bn_set(&r, f << 1);
        dz_bn_set(&s, 1);
        dz_bn_shl(&s, 1 - e);
        dz_bn_set(&mp, 1);
        dz_bn_set(&mm, 1);
    } else {
        dz_bn_set(&r, f << 2);
        dz_bn_set(&s, 1);
        dz_bn_shl(&s, 2 - e);
        dz_bn_set(&mp, 2);
        dz_bn_set(&mm, 1);
    }
    // k: the power of ten just above v's upper bound, estimated, then made exact.
    int k = (int)ceil(log10(single ? (double)(float)v : v) - 1e-10);
    if (k >= 0) {
        dz_bn_mul_pow10(&s, k);
    } else {
        dz_bn_mul_pow10(&r, -k);
        dz_bn_mul_pow10(&mp, -k);
        dz_bn_mul_pow10(&mm, -k);
    }
    for (;;) {
        const int c = dz_bn_cmp_sum(&r, &mp, &s);
        if (even ? c < 0 : c <= 0) { break; }
        dz_bn_mul(&s, 10);
        ++k;
    }
    for (;;) {
        dz_bn r10 = r, mp10 = mp;
        dz_bn_mul(&r10, 10);
        dz_bn_mul(&mp10, 10);
        const int c = dz_bn_cmp_sum(&r10, &mp10, &s);
        if (even ? c >= 0 : c > 0) { break; }
        r = r10;
        mp = mp10;
        dz_bn_mul(&mm, 10);
        --k;
    }
    size_t n = 0;
    for (;;) {
        dz_bn_mul(&r, 10);
        dz_bn_mul(&mp, 10);
        dz_bn_mul(&mm, 10);
        int d = 0;
        if (r.n <= 2 && s.n <= 2) {
            // Both fit in 64 bits: one division.
            const uint64_t r64 = dz_bn_u64(&r), s64 = dz_bn_u64(&s);
            d = (int)(r64 / s64);
            dz_bn_set(&r, r64 % s64);
        } else {
            while (dz_bn_cmp(&r, &s) >= 0) {
                dz_bn_sub(&r, &s);
                ++d;
            }
        }
        const int lo = dz_bn_cmp(&r, &mm);
        const int hi = dz_bn_cmp_sum(&r, &mp, &s);
        const bool low = even ? lo <= 0 : lo < 0;
        const bool high = even ? hi >= 0 : hi > 0;
        if (!low && !high) {
            digits[n++] = (char)('0' + d);
            continue;
        }
        if (low && high) {
            // Both read back: the closer, and on a tie the even digit, as `printf` rounds.
            const int c = dz_bn_cmp_sum(&r, &r, &s);
            if (c > 0 || (c == 0 && (d & 1))) { ++d; }
        } else if (high) {
            ++d;
        }
        digits[n++] = (char)('0' + d);
        break;
    }
    // A last digit rounded up to ten carries.
    for (size_t i = n; i-- > 0;) {
        if (digits[i] <= '9') { break; }
        digits[i] = '0';
        if (i == 0) {
            memmove(digits + 1, digits, n);
            digits[0] = '1';
            ++n;
            ++k;
        } else {
            ++digits[i - 1];
        }
    }
    while (n > 1 && digits[n - 1] == '0') { --n; }
    *exponent = k - 1;
    return n;
}

#define DZ_PUT(ch) do { if (n < cap) { buf[n++] = (ch); } } while (0)

// `value` as `{}` writes it: plain decimal, no exponent, no point when it is whole.
static size_t dz_shortest_fixed(double value, bool single, char* buf, size_t cap) {
    size_t n = 0;
    if (signbit(value)) { DZ_PUT('-'); }
    if (value == 0) {
        DZ_PUT('0');
        return n;
    }
    char digits[24];
    int exponent = 0;
    const size_t count = dz_shortest_digits(value < 0 ? -value : value, single, digits, &exponent);
    const long point = (long)exponent + 1;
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

const dz_SourceLocation dz_loc_none = { "", "", 0, 0 };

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


