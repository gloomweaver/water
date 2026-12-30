/* Declarations for tests/run/cimport.water, in the shapes that real headers use. */
#ifndef NATIVE_H
#define NATIVE_H
#include <stddef.h>

#define NAT_SMALL 7
#define NAT_MASK (NAT_SMALL | (1 << 4))
#define NAT_NEG (-3)
#define NAT_OCTAL 010
#define NAT_BIG 0xffffffffffffffffULL
#define NAT_NAME "water" "\x21" "\t\"q\""
#define NAT_HALF 0.5
#define NAT_CALL(x) ((x) + 1)
#define NAT_CAST ((void *)0)
#define nat_length strlen

typedef unsigned int nat_u32;
typedef struct nat_opaque nat_opaque;
typedef int (*nat_callback)(void *, int, char **);
enum nat_color { NAT_RED, NAT_GREEN = 5, NAT_BLUE, NAT_MIX = NAT_GREEN | NAT_BLUE << 4 };
typedef struct { int quot, rem; } nat_div;
struct nat_nested { struct { int a; } b[3]; void (*f)(int); };
static inline int nat_inline(int x) { if (x) { return x; } return 0; }

extern size_t strlen(const char *s) __attribute__((__nonnull__(1)));
long strtol(const char *__restrict s, char **__restrict end, int base);
int snprintf(char *buf, size_t n, const char *fmt, ...);
int abs(int x), (toupper)(int c);
double ldexp(double x, int e);
float fabsf(float);
void *memcpy(void *to, const void *from, size_t n);
int memcmp(const void *a, const void *b, size_t n);
unsigned int nat_renamed(int) __asm__("toupper");
nat_div div(int a, int b);
long double fabsl(long double x);
int nat_visit(nat_opaque *p, nat_callback f);
int (*nat_getter(int which))(void);
double frexp(double x, int *e);

#endif
