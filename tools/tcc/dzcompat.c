/* What MinGW-w64's headers ask of the C runtime that msvcrt.dll does not export, and GCC
   finds in MinGW's own libmsvcrt.a and libmingwex.a (T-0720). `tools/release.py tcc`
   builds it into the bundled TCC's libtcc1.a, which every link through it takes. */

/* msvcrt's FILE, as MinGW-w64's _iobuf lays it out. */
typedef struct {
    char *_ptr;
    int _cnt;
    char *_base;
    int _flag;
    int _file;
    int _charbuf;
    int _bufsiz;
    char *_tmpfname;
} dz_iobuf;

extern dz_iobuf *__cdecl __iob_func(void);

/* stdin, stdout and stderr, which the headers name as UCRT does. */
void *__cdecl __acrt_iob_func(unsigned index) {
    return &__iob_func()[index];
}

/* isnan, which math.h asks of MinGW's libmingwex. */
int __cdecl __isnan(double x) { return x != x; }
int __cdecl __isnanf(float x) { return x != x; }
int __cdecl __isnanl(long double x) { return x != x; }

/* strtod, which stdlib.h names __strtod for MinGW's C99 one: msvcrt's. */
extern double __cdecl strtod(const char *s, char **end);
double __cdecl __strtod(const char *s, char **end) { return strtod(s, end); }

/* vsnprintf as C99 has it, which stdio.h names __ms_vsnprintf: msvcrt's _vsnprintf,
   which returns -1 and may leave the buffer unterminated when the text is cut short, so
   then the length the whole text needs, as _vscprintf counts it, and a terminator. */
#include <stdarg.h>
typedef unsigned long long dz_size;
extern int __cdecl _vsnprintf(char *d, dz_size n, const char *format, va_list args);
extern int __cdecl _vscprintf(const char *format, va_list args);
int __cdecl __ms_vsnprintf(char *d, dz_size n, const char *format, va_list args) {
    va_list again;
    va_copy(again, args);
    int written = n > 0 ? _vsnprintf(d, n, format, args) : -1;
    if (written < 0 || (dz_size)written >= n) {
        if (n > 0) {
            d[n - 1] = 0;
        }
        written = _vscprintf(format, again);
    }
    va_end(again);
    return written;
}

/* C99's long long and float conversions, which msvcrt.dll has under its own names or
   not at all. A float parsed as a double and rounded again may differ from strtof's in
   the last bit, for a decimal halfway between two floats; TCC's long double is a double. */
extern long long __cdecl _atoi64(const char *s);
extern long long __cdecl _strtoi64(const char *s, char **end, int base);
extern unsigned long long __cdecl _strtoui64(const char *s, char **end, int base);
extern long long __cdecl _wcstoi64(const unsigned short *s, unsigned short **end, int base);
extern unsigned long long __cdecl _wcstoui64(const unsigned short *s, unsigned short **end, int base);
extern double __cdecl wcstod(const unsigned short *s, unsigned short **end);
long long __cdecl atoll(const char *s) { return _atoi64(s); }
typedef struct { long long quot, rem; } dz_lldiv;
dz_lldiv __cdecl lldiv(long long n, long long d) { dz_lldiv r = { n / d, n % d }; return r; }
long long __cdecl strtoll(const char *s, char **end, int base) { return _strtoi64(s, end, base); }
unsigned long long __cdecl strtoull(const char *s, char **end, int base) { return _strtoui64(s, end, base); }
long long __cdecl wcstoll(const unsigned short *s, unsigned short **end, int base) { return _wcstoi64(s, end, base); }
unsigned long long __cdecl wcstoull(const unsigned short *s, unsigned short **end, int base) { return _wcstoui64(s, end, base); }
float __cdecl strtof(const char *s, char **end) { return (float)strtod(s, end); }
long double __cdecl strtold(const char *s, char **end) { return strtod(s, end); }
float __cdecl wcstof(const unsigned short *s, unsigned short **end) { return (float)wcstod(s, end); }
double __cdecl __mingw_strtod(const char *s, char **end) { return strtod(s, end); }
float __cdecl __mingw_strtof(const char *s, char **end) { return (float)strtod(s, end); }
long double __cdecl __mingw_strtold(const char *s, char **end) { return strtod(s, end); }
float __cdecl __mingw_wcstof(const unsigned short *s, unsigned short **end) { return (float)wcstod(s, end); }
