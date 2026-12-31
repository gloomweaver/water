// The parts of C's library that rt.c needs, for WebAssembly, where there is none. The page or program around the module (the host)
// gives the rest through the few functions at the end of this block.
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
typedef long ssize_t;
typedef int FILE;
#define stdout ((FILE *)1)
#define stderr ((FILE *)2)

// Addresses have 64 bits like everywhere else in Water, but a host only gets 32, because no program here has more memory than that.
#define HOST(name) __attribute__((import_module("water"), import_name(#name)))
typedef uint32_t addr;
#define ADDR(p) ((addr)(uintptr_t)(p))
HOST(write) void host_write(int32_t fd, addr p, int32_t n);
HOST(exit) _Noreturn void host_exit(int32_t code);
// Does `what` with up to two texts and a number. The result is at least 0, or a negative error number. If the host has a text to
// give back, the result is its length, and `take` copies it.
HOST(call) int64_t host_call(int32_t what, addr a, int32_t an, addr b, int32_t bn, int64_t n);
HOST(take) void host_take(addr to);
HOST(clock) int64_t host_clock(int32_t monotonic);
HOST(random) int64_t host_random(void);
HOST(digits) int32_t host_digits(double v, int32_t precision, addr to);  // like `%.*e` of printf
HOST(parse) double host_parse(addr p, int32_t n);  // not a number that `strtod` reads as a whole: a NaN with the lowest bit set

// With bulk memory these become one instruction each.
void *memcpy(void *a, const void *b, size_t n) { return __builtin_memcpy(a, b, n); }
void *memmove(void *a, const void *b, size_t n) { return __builtin_memmove(a, b, n); }
void *memset(void *a, int c, size_t n) { return __builtin_memset(a, c, n); }
int memcmp(const void *a, const void *b, size_t n) {
  const unsigned char *x = a, *y = b;
  for (; n >= 8; x += 8, y += 8, n -= 8) { uint64_t v, w; __builtin_memcpy(&v, x, 8); __builtin_memcpy(&w, y, 8); if (v != w) break; }
  for (; n; x++, y++, n--) if (*x != *y) return *x - *y;
  return 0;
}
static void *memchr(const void *a, int c, size_t n) { for (const unsigned char *p = a; n--; p++) if (*p == (unsigned char)c) return (void *)p; return 0; }
static void *memmem(const void *a, size_t n, const void *b, size_t k) {
  for (const char *p = a, *e = p + n; (size_t)(e - p) >= k && (p = memchr(p, *(const char *)b, e - p - k + 1)); p++) if (!memcmp(p, b, k)) return (void *)p;
  return 0;
}
static size_t strlen(const char *s) { size_t n = 0; while (s[n]) n++; return n; }
static char *strchr(const char *s, int c) { for (;; s++) { if (*s == (char)c) return (char *)s; if (!*s) return 0; } }

// ---- the heap: blocks of fixed sizes, four of them between a power of two and the next, and a list of free blocks for each size

#ifndef HEAP
extern char __heap_base;
#define HEAP &__heap_base  // where it starts
#endif
typedef struct Block { struct Block *next; int64_t kind; } Block;  // `next` is only used while the block is free
static Block *unused[160];
static char *heap_at, *heap_end;
static int size_kind(size_t n) {
  if (n <= 64) return n ? (int)((n - 1) / 16) : 0;
  int top = 63 - __builtin_clzll(n - 1); return (top - 5) * 4 + (int)((n - 1) >> (top - 2) & 3);
}
static size_t kind_size(int k) { return k < 4 ? (size_t)(k + 1) * 16 : (size_t)(5 + k % 4) << (k / 4 + 3); }
static void *malloc(size_t n) {
  if (n > 1u << 31) return 0;
  int k = size_kind(n); Block *b = unused[k];
  if (b) { unused[k] = b->next; return b + 1; }
  size_t size = sizeof(Block) + kind_size(k);
  if (!heap_at) { heap_at = (char *)(((uintptr_t)(HEAP) + 15) & ~(uintptr_t)15); heap_end = (char *)(__builtin_wasm_memory_size(0) << 16); }
  if ((size_t)(heap_end - heap_at) < size) {
    size_t need = (size - (heap_end - heap_at) + 65535) >> 16, more = (uintptr_t)heap_end >> 19;  // an eighth more at least
    if (__builtin_wasm_memory_grow(0, more > need ? more : need) != (size_t)-1) heap_end = (char *)(__builtin_wasm_memory_size(0) << 16);
    else if (__builtin_wasm_memory_grow(0, need) != (size_t)-1) heap_end = (char *)(__builtin_wasm_memory_size(0) << 16);
    else return 0;
  }
  b = (Block *)heap_at; heap_at += size; b->kind = k; return b + 1;
}
static void free(void *p) { if (!p) return; Block *b = (Block *)p - 1; b->next = unused[b->kind]; unused[b->kind] = b; }
static void *calloc(size_t n, size_t size) { void *p = malloc(n * size); if (p) memset(p, 0, n * size); return p; }
#define SIZE_OF(p) kind_size((int)((Block *)(p) - 1)->kind)
static void *realloc(void *p, size_t n) {
  if (!p) return malloc(n);
  size_t have = SIZE_OF(p); if (n <= have) return p;
  void *q = malloc(n); if (q) { memcpy(q, p, have); free(p); } return q;
}

// ---- output, which the module collects, because each call of the host takes a while

static char out_buf[4096]; static int out_n;
static int fflush(FILE *f) { (void)f; if (out_n) host_write(1, ADDR(out_buf), out_n); out_n = 0; return 0; }
#ifdef ALONE  // somebody watches, so lines appear at once, unless there are too many
static void line_ends(void) {
  static int lines; static int64_t last;
  if (lines++ > 200) { int64_t now = host_clock(1); if (now - last < 16000000) return; last = now; }
  fflush(stdout);
}
#endif
static size_t fwrite(const void *p, size_t size, size_t n, FILE *f) {
  n *= size;
  if (f != stdout) { host_write(2, ADDR(p), (int32_t)n); return n; }
  if (out_n + n > sizeof out_buf) fflush(stdout);
  if (n > sizeof out_buf) host_write(1, ADDR(p), (int32_t)n); else { memcpy(out_buf + out_n, p, n); out_n += (int)n; }
#ifdef ALONE
  if (n && ((const char *)p)[n - 1] == '\n') line_ends();
#endif
  return n;
}
static int fputs(const char *s, FILE *f) { fwrite(s, 1, strlen(s), f); return 0; }
static int fputc(int c, FILE *f) { char b = (char)c; fwrite(&b, 1, 1, f); return c; }
#define putchar(c) fputc(c, stdout)
#define flockfile(f) ((void)0)
#define funlockfile(f) ((void)0)
static _Noreturn void exit(int code) { fflush(stdout); host_exit(code); }

// What rt.c uses of `printf`: %s %d %u %x %c %p %%, with `ll`, a precision for %s and %e, and a width with zeros for %x
static int vsnprintf(char *to, size_t room, const char *f, va_list a) {
  size_t n = 0;
#define ADD(c) do { char c_ = (c); if (n + 1 < room) to[n] = c_; n++; } while (0)
  for (; *f; f++) {
    if (*f != '%') { ADD(*f); continue; }
    int width = 0, precision = -1, big = 0; char b[72]; f++;
    while (*f >= '0' && *f <= '9') width = width * 10 + *f++ - '0';
    if (*f == '.') { precision = 0; if (*++f == '*') { precision = va_arg(a, int); f++; } else while (*f >= '0' && *f <= '9') precision = precision * 10 + *f++ - '0'; }
    while (*f == 'l') { big = 1; f++; }
    if (*f == '%') ADD('%');
    else if (*f == 'c') ADD((char)va_arg(a, int));
    else if (*f == 's') { const char *s = va_arg(a, const char *); for (int i = 0; (precision < 0 || i < precision) && s[i]; i++) ADD(s[i]); }
    else if (*f == 'e') { int k = host_digits(va_arg(a, double), precision, ADDR(b)); for (int i = 0; i < k; i++) ADD(b[i]); }
    else {
      uint64_t v, base = *f == 'd' || *f == 'u' ? 10 : 16; int k = 0, minus = 0;
      if (*f == 'p') { v = (uintptr_t)va_arg(a, void *); ADD('0'); ADD('x'); }
      else if (*f == 'd') { int64_t s = big ? va_arg(a, long long) : va_arg(a, int); minus = s < 0; v = minus ? 0 - (uint64_t)s : (uint64_t)s; }
      else v = big ? va_arg(a, unsigned long long) : va_arg(a, unsigned);
      do b[k++] = "0123456789abcdef"[v % base]; while (v /= base);
      while (k < width) b[k++] = '0';
      if (minus) ADD('-');
      while (k) ADD(b[--k]);
    }
  }
#undef ADD
  if (room) to[n < room ? n : room - 1] = 0;
  return (int)n;
}
static int snprintf(char *to, size_t room, const char *f, ...) { va_list a; va_start(a, f); int n = vsnprintf(to, room, f, a); va_end(a); return n; }
static int sprintf(char *to, const char *f, ...) { va_list a; va_start(a, f); int n = vsnprintf(to, 1 << 30, f, a); va_end(a); return n; }
static int fprintf(FILE *to, const char *f, ...) {
  va_list a; va_start(a, f); char b[8192]; int n = vsnprintf(b, sizeof b, f, a); va_end(a);
  fwrite(b, 1, n < (int)sizeof b ? n : (int)sizeof b - 1, to); return n;
}

static int atoi(const char *s) { int minus = *s == '-', n = 0; if (*s == '-' || *s == '+') s++; while (*s >= '0' && *s <= '9') n = n * 10 + *s++ - '0'; return minus ? -n : n; }
static double strtod(const char *s, char **end) { (void)end; return host_parse(ADDR(s), (int32_t)strlen(s)); }
static float strtof(const char *s, char **end) { return (float)strtod(s, end); }
#define signbit(x) __builtin_signbit(x)
#define isinf(x) __builtin_isinf(x)

// A program has one thread here, so nobody else holds a lock.
typedef int pthread_mutex_t, pthread_cond_t, jmp_buf[1];
#define PTHREAD_MUTEX_INITIALIZER 0
#define pthread_mutex_init(m, a) ((void)(m))
#define pthread_mutex_destroy(m) ((void)(m))
#define pthread_mutex_lock(m) ((void)(m))
#define pthread_mutex_unlock(m) ((void)(m))
#define pthread_cond_init(c, a) ((void)(c))
#define pthread_cond_destroy(c) ((void)(c))
#ifdef ALONE  // tasks take turns, see alone.c
static void park(void *what), wake(void *what, int all);
#define pthread_cond_signal(c) wake(c, 0)
#define pthread_cond_broadcast(c) wake(c, 1)
#define pthread_cond_wait(c, m) park(c)
#else
#define pthread_cond_signal(c) ((void)(c))
#define pthread_cond_broadcast(c) ((void)(c))
#define pthread_cond_wait(c, m) (fflush(stdout), fputs("this program waits for a channel, and nothing else runs that could use it\n", stderr), exit(101))
#endif
#define longjmp(b, v) __builtin_trap()  // only tests catch failures

// The compiler calls it for `mix` in rt.c.
__int128 __multi3(__int128 a, __int128 b) {
  uint64_t x = (uint64_t)a, y = (uint64_t)b, xl = (uint32_t)x, xh = x >> 32, yl = (uint32_t)y, yh = y >> 32;
  uint64_t ll = xl * yl, lh = xl * yh, hl = xh * yl, mid = (ll >> 32) + (uint32_t)lh + (uint32_t)hl;
  uint64_t high = xh * yh + (lh >> 32) + (hl >> 32) + (mid >> 32) + (uint64_t)(a >> 64) * y + x * (uint64_t)(b >> 64);
  return (__int128)((unsigned __int128)high << 64 | (mid << 32 | (uint32_t)ll));
}
