/* va_list as TCC's stdarg.h has it, which MinGW-w64's headers take from here (T-0720).
   Dazzle's own, laid over MinGW-w64's crt/vadefs.h, which is GCC's builtin one. */
#ifndef _INC_VADEFS
#define _INC_VADEFS
#include <stdarg.h>
#ifndef __GNUC_VA_LIST
#define __GNUC_VA_LIST
typedef va_list __gnuc_va_list;
#endif
#define _VA_LIST_DEFINED
#endif
