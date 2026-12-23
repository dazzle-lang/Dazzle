#ifndef CNUM_H
#define CNUM_H

#define MASK 0xFFFFFFFF
#define BIG 5000000000
#define FULL 0xFFFFFFFFFFFFFFFFULL
#define ALL_ONES (~0ULL)
#define SHIFTED (1LL << 40)
#define HIGH (1ULL << 63)
#define LOWEST (-9223372036854775807LL - 1)
#define NEG (-5000000000)
/* C's `-` of an unsigned number wraps at its width: 2147483648 and 4294967295. */
#define NEG_HEX -0x80000000
#define NEG_UNSIGNED -1u
#define EIGHT 128
#define SMALL 7
#define RATIO 1.1
enum Edge { TOP = 0x7FFFFFFF, LOW = 1, UNDER = -5 };

static inline unsigned long long low_bits(unsigned long long v) { return v & MASK; }

#endif
