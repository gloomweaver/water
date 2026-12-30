// SPDX-License-Identifier: MIT-0

// Runs an expression for a debugger, in a process of its own that has no capabilities. The variables are in the program that stopped.
// This one gets copies of what the expression touches: it asks for the memory over its output, and the debugger answers on its input.
// So nothing in the program changes, hangs or crashes.
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#ifndef MAP_NORESERVE
#define MAP_NORESERVE 0
#endif

typedef struct { char *p; int64_t n; char *own; } Str;
typedef struct { char *p; int64_t n, cap; } List;
void rt_str_drop(Str *s);
enum { ANSWER, READ };  // what a message to the debugger is
enum { GONE = 102, OUTSIDE, BIG };  // exit codes, which the script for LLDB knows
#define MOST (1ll << 32)
#define PAGES 64  // how much is fetched at once when elements are read in order

static uint64_t *at; static int64_t vars;
static int64_t fetched;
// The elements of a list. A page of them comes when it is touched.
typedef struct { char *to; size_t size; uint64_t from; int64_t bytes, element; void (*fix)(void *); size_t last, ahead; } Region;
static Region *regions; static int64_t count, room;
static void **blocks; static int64_t used, space;
static size_t page;

static void send(const void *b, size_t n) {
  for (const char *p = b; n;) { ssize_t k = write(1, p, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) _exit(0); p += k; n -= k; }
}
static void receive(void *b, size_t n) {
  for (char *p = b; n;) { ssize_t k = read(0, p, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) _exit(0); p += k; n -= k; }
}
static void ask_for(void *to, uint64_t from, int64_t n) {
  if ((fetched += n) > 1ll << 30) _exit(BIG);
  int64_t ask[3] = {READ, (int64_t)from, n}, fine; send(ask, sizeof ask); receive(&fine, sizeof fine);
  if (!fine) _exit(GONE);
  receive(to, n);
}
// Small values often lie next to each other, and each question takes a while. So these come with all that is in the same 4 KiB, which are
// there as a whole or not at all.
#define NEAR 4096
static struct { uint64_t from; char b[NEAR]; } near_[256];
static void fetch(void *to, uint64_t from, int64_t n) {
  if (n <= 0) return;
  if (n > NEAR) { ask_for(to, from, n); return; }
  for (char *p = to; n;) {
    uint64_t start = from / NEAR * NEAR; int64_t at_ = from - start, k = NEAR - at_ < n ? NEAR - at_ : n;
    __typeof__(near_[0]) *c = &near_[start / NEAR % 256];
    if (c->from != start) { c->from = 0; ask_for(c->b, start, NEAR); c->from = start; }
    memcpy(p, c->b + at_, k); p += k; from += k; n -= k;
  }
}
static void *block(size_t n) {
  if (used == space) { space = space * 2 + 64; blocks = realloc(blocks, space * sizeof *blocks); if (!blocks) _exit(BIG); }
  void *p = malloc(n ? n : 1); if (!p) _exit(BIG);
  return blocks[used++] = p;
}
static char *later(uint64_t from, int64_t bytes, int64_t element, void (*fix)(void *)) {
  size_t size = (bytes + page - 1) / page * page;
  char *p = mmap(0, size, PROT_NONE, MAP_PRIVATE | MAP_ANON | MAP_NORESERVE, -1, 0); if (p == MAP_FAILED) _exit(BIG);
  if (count == room) { room = room * 2 + 64; regions = realloc(regions, room * sizeof *regions); if (!regions) _exit(BIG); }
  regions[count++] = (Region){p, size, from, bytes, element, fix, 0, 1};
  return p;
}
static void touched(int sig, siginfo_t *info, void *context) {
  (void)sig; (void)context;
  char *a = info->si_addr; int64_t i = count - 1;
  while (i >= 0 && (a < regions[i].to || a >= regions[i].to + regions[i].size)) i--;
  if (i < 0) _exit(OUTSIDE);
  Region r = regions[i];  // `fix` can add others
  size_t from = (a - r.to) / page * page, n = page;
  if (from && from == r.last) { r.ahead = r.ahead * 2 > PAGES ? PAGES : r.ahead * 2; n = page * r.ahead; }
  if (n > r.size - from) n = r.size - from;
  regions[i].last = from + n; regions[i].ahead = r.ahead;
  // Whole elements, because a page may begin in the middle of one
  int64_t low = from / r.element * r.element, high = (from + n + r.element - 1) / r.element * r.element;
  if (high > r.bytes) high = r.bytes;
  char *b = malloc(high - low); if (!b) _exit(BIG);
  fetch(b, r.from + low, high - low);
  if (r.fix) for (int64_t k = 0; k < high - low; k += r.element) r.fix(b + k);
  if (mprotect(r.to + from, n, PROT_READ | PROT_WRITE)) _exit(BIG);
  int64_t end = (int64_t)(from + n) < r.bytes ? (int64_t)(from + n) : r.bytes;
  memcpy(r.to + from, b + (from - low), end - from); free(b);
}

// ---- what the compiler calls for the parts of a value

void *rt_probe_var(int64_t i, int64_t n) { if (i >= vars || !at[i]) _exit(GONE); void *p = block(n); fetch(p, at[i], n); return p; }
void rt_probe_str(Str *s) {
  s->own = 0;
  if (s->n < 0 || s->n > MOST) _exit(GONE);
  uint64_t from = (uintptr_t)s->p;
  if (s->n > 1 << 16) { s->p = later(from, s->n, 1, 0); return; }
  s->p = block(s->n); fetch(s->p, from, s->n);
}
// The lowest bit of `cap` says that a list frees its memory.
void rt_probe_list(List *l, int64_t element, void (*fix)(void *)) {
  if (l->n < 0 || l->n > MOST) _exit(GONE);
  l->cap = l->n * 2;
  if (l->n * element) l->p = later((uintptr_t)l->p, l->n * element, element, fix);
}
void rt_probe_soa(List *l, int64_t row) {
  l->cap &= ~1ll;
  if (l->n < 0 || l->n > MOST || l->cap / 2 < l->n) _exit(GONE);
  if (l->n * row) l->p = later((uintptr_t)l->p, l->cap / 2 * row, 1, 0);
}
static void no_call(void) { _exit(OUTSIDE); }
void rt_probe_fn(void **f) { f[0] = (void *)no_call; f[1] = 0; }

int rt_probe_serve(void (*take)(char *), void (*run)(char *env, Str *out), int64_t captured) {
  page = sysconf(_SC_PAGESIZE);
  struct sigaction s = {.sa_sigaction = touched, .sa_flags = SA_SIGINFO | SA_NODEFER};
  sigaction(SIGSEGV, &s, 0); sigaction(SIGBUS, &s, 0);
  for (;;) {
    receive(&vars, sizeof vars); if (vars < 0 || vars > 1 << 20) return 1;
    at = realloc(at, (vars + 1) * sizeof *at); receive(at, vars * sizeof *at);
    fetched = 0; for (int i = 0; i < 256; i++) near_[i].from = 0;
    char *env = block(8 * captured); take(env);
    Str out; run(env, &out);
    // It is the only element of a list, which writes texts with quotes.
    int64_t n = out.n - 2, cut = n > 100000;
    if (cut) { n = 100000; while (n > 0 && (out.p[n + 1] & 0xc0) == 0x80) n--; }
    int64_t head[3] = {ANSWER, cut, n}; send(head, sizeof head); send(out.p + 1, n);
    rt_str_drop(&out);
    for (int64_t i = 0; i < count; i++) munmap(regions[i].to, regions[i].size);
    while (used) free(blocks[--used]);
    count = 0;
  }
}
