// Runtime for compiled Water programs. Linked into every binary.
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <setjmp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef struct { char *p; int64_t n; } Str;
typedef struct { char *p; int64_t n, cap; } List;

// ---- memory: a bump arena, or malloc when no arena is selected

typedef struct Chunk { struct Chunk *next; size_t used, size; } Chunk;
typedef struct { Chunk *head; pthread_mutex_t lock; } Arena;
static __thread Arena *current;

static void die_oom(void) { fputs("out of memory\n", stderr); exit(1); }

void *rt_alloc(int64_t n) {
  if (n <= 0) n = 1;
  if (!current) { void *p = malloc(n); if (!p) die_oom(); return p; }
  n = (n + 15) & ~15;
  pthread_mutex_lock(&current->lock);
  Chunk *c = current->head;
  if (!c || c->used + n > c->size) {
    size_t size = c ? c->size * 2 : 4096;
    if (size > 1 << 24) size = 1 << 24;
    if (size < (size_t)n) size = n;
    Chunk *k = malloc(sizeof(Chunk) + 16 + size);
    if (!k) die_oom();
    k->next = c; k->used = 0; k->size = size;
    current->head = c = k;
  }
  char *p = (char *)(((uintptr_t)(c + 1) + 15) & ~(uintptr_t)15) + c->used;
  c->used += n;
  pthread_mutex_unlock(&current->lock);
  return p;
}
Arena *rt_arena_new(void) {
  Arena *a = calloc(1, sizeof *a);
  if (!a) die_oom();
  pthread_mutex_init(&a->lock, 0);
  return a;
}
void rt_arena_free(Arena *a) {
  for (Chunk *c = a->head; c;) { Chunk *n = c->next; free(c); c = n; }
  free(a);
}
Arena *rt_arena_set(Arena *a) { Arena *old = current; current = a; return old; }

// ---- failure

static __thread jmp_buf *catcher;
static __thread char failure[4096];

void rt_fail(const char *pos, const char *msg, int64_t n) {
  if (catcher) { snprintf(failure, sizeof failure, "%s: %.*s", pos, (int)n, msg); longjmp(*catcher, 1); }
  fflush(stdout);
  fprintf(stderr, "%s: panic: %.*s\n", pos, (int)n, msg);
  exit(101);
}
void rt_panic(const char *pos, Str *s) { rt_fail(pos, s->p, s->n); }
void rt_oob(const char *pos, int64_t i, int64_t n) {
  char b[96]; int k = snprintf(b, sizeof b, "index %lld is out of range for length %lld", (long long)i, (long long)n);
  rt_fail(pos, b, k);
}
void rt_bad_slice(const char *pos, int64_t a, int64_t b_, int64_t n) {
  char b[96]; int k = snprintf(b, sizeof b, "range %lld..%lld is out of range for length %lld", (long long)a, (long long)b_, (long long)n);
  rt_fail(pos, b, k);
}
void rt_div_zero(const char *pos) { rt_fail(pos, "division by zero", 16); }

// ---- strings

void rt_str_concat(Str *o, Str *a, Str *b) {
  Str r; r.n = a->n + b->n; r.p = rt_alloc(r.n);
  memcpy(r.p, a->p, a->n); memcpy(r.p + a->n, b->p, b->n); *o = r;
}
void rt_str_copy(Str *o, Str *a) { Str r = {rt_alloc(a->n), a->n}; memcpy(r.p, a->p, a->n); *o = r; }
int64_t rt_str_eq(Str *a, Str *b) { return a->n == b->n && !memcmp(a->p, b->p, a->n); }
int64_t rt_str_cmp(Str *a, Str *b) {
  int64_t n = a->n < b->n ? a->n : b->n; int c = memcmp(a->p, b->p, n);
  return c ? c : (a->n > b->n) - (a->n < b->n);
}

// ---- lists

void rt_grow(List *l, int64_t size) {
  if (l->n < l->cap) return;
  int64_t cap = l->cap < 4 ? 4 : l->cap * 2;
  char *p = rt_alloc(cap * size);
  if (l->n) memcpy(p, l->p, l->n * size);
  l->p = p; l->cap = cap;
}
// Struct of arrays: column k starts at cap * offs[k]. cap is a multiple of 8, so columns stay aligned.
void rt_soa_grow(List *l, int64_t *sizes, int64_t cols) {
  if (l->n < l->cap) return;
  int64_t cap = l->cap ? l->cap * 2 : 8, total = 0;
  for (int64_t k = 0; k < cols; k++) total += sizes[k];
  char *p = rt_alloc(cap * total);
  for (int64_t k = 0, o = 0; k < cols; o += sizes[k++])
    if (l->n) memcpy(p + cap * o, l->p + l->cap * o, l->n * sizes[k]);
  l->p = p; l->cap = cap;
}
void *rt_dup(void *p, int64_t used, int64_t size) { char *q = rt_alloc(size); if (used) memcpy(q, p, used); return q; }

// ---- formatting

static __thread char *sb; static __thread size_t sn, sc;
static void put(const char *p, size_t n) {
  if (sn + n > sc) { sc = (sn + n) * 2 + 64; sb = realloc(sb, sc); if (!sb) die_oom(); }
  memcpy(sb + sn, p, n); sn += n;
}
void rt_show_begin(void) { sn = 0; }
void rt_show_lit(const char *s) { put(s, strlen(s)); }
void rt_show_str(Str *s) { put(s->p, s->n); }
void rt_show_int(int64_t v) { char b[32]; put(b, snprintf(b, sizeof b, "%lld", (long long)v)); }
void rt_show_uint(uint64_t v) { char b[32]; put(b, snprintf(b, sizeof b, "%llu", (unsigned long long)v)); }
void rt_show_bool(int64_t v) { rt_show_lit(v ? "true" : "false"); }
void rt_show_f64(double v) {
  char b[40]; int n;
  for (int p = 1; p <= 17; p++) { n = snprintf(b, sizeof b, "%.*g", p, v); if (strtod(b, 0) == v) break; }
  put(b, n);
  if (!strpbrk(b, ".eni")) put(".0", 2);
}
static int utf8(int64_t c, char *b) {
  if (c < 0x80) { b[0] = c; return 1; }
  if (c < 0x800) { b[0] = 0xC0 | c >> 6; b[1] = 0x80 | (c & 63); return 2; }
  if (c < 0x10000) { b[0] = 0xE0 | c >> 12; b[1] = 0x80 | (c >> 6 & 63); b[2] = 0x80 | (c & 63); return 3; }
  b[0] = 0xF0 | c >> 18; b[1] = 0x80 | (c >> 12 & 63); b[2] = 0x80 | (c >> 6 & 63); b[3] = 0x80 | (c & 63); return 4;
}
void rt_show_char(int64_t c) { char b[4]; put(b, utf8(c, b)); }
static void quote_byte(unsigned char c, char q) {
  char b[8];
  if (c == q || c == '\\') { b[0] = '\\'; b[1] = c; put(b, 2); }
  else if (c == '\n') put("\\n", 2); else if (c == '\t') put("\\t", 2); else if (c == '\r') put("\\r", 2);
  else if (c < 32 || c == 127) put(b, snprintf(b, sizeof b, "\\x%02x", c)); else put((char *)&c, 1);
}
void rt_show_strq(Str *s) { put("\"", 1); for (int64_t i = 0; i < s->n; i++) quote_byte(s->p[i], '"'); put("\"", 1); }
void rt_show_charq(int64_t c) { put("'", 1); if (c < 128) quote_byte(c, '\''); else rt_show_char(c); put("'", 1); }
void rt_show_end(Str *o) { Str r = {rt_alloc(sn), sn}; if (sn) memcpy(r.p, sb, sn); *o = r; }
void rt_show_print(void) { put("\n", 1); fwrite(sb, 1, sn, stdout); }
void rt_show_eprint(void) { fflush(stdout); put("\n", 1); fwrite(sb, 1, sn, stderr); }
void rt_show_fail(const char *pos) { put("", 1); rt_fail(pos, sb, sn - 1); }

// ---- capabilities

static __thread int last_errno;
static char *cstr(Str *s) { char *c = malloc(s->n + 1); if (!c) die_oom(); memcpy(c, s->p, s->n); c[s->n] = 0; return c; }
void rt_last_error(Str *o) {
  if (!last_errno) { *o = (Str){"", 0}; return; }
  Str e = {strerror(last_errno), 0}; e.n = strlen(e.p); rt_str_copy(o, &e);
}
void rt_fs_read(Str *o, Str *path) {
  *o = (Str){"", 0}; last_errno = 0;
  if (memchr(path->p, 0, path->n)) { last_errno = EINVAL; return; }
  char *c = cstr(path); FILE *f = fopen(c, "rb"); free(c);
  if (!f) { last_errno = errno; return; }
  size_t n = 0, cap = 0; char *b = 0, t[65536]; size_t k;
  while ((k = fread(t, 1, sizeof t, f)) > 0) {
    if (n + k > cap) { cap = (n + k) * 2; b = realloc(b, cap); if (!b) die_oom(); }
    memcpy(b + n, t, k); n += k;
  }
  if (ferror(f)) last_errno = errno ? errno : EIO;
  fclose(f);
  if (!last_errno) { Str r = {b, n}; rt_str_copy(o, &r); }
  free(b);
}
void rt_fs_write(Str *path, Str *data) {
  last_errno = 0;
  if (memchr(path->p, 0, path->n)) { last_errno = EINVAL; return; }
  char *c = cstr(path); FILE *f = fopen(c, "wb"); free(c);
  if (!f) { last_errno = errno; return; }
  if (fwrite(data->p, 1, data->n, f) != (size_t)data->n) last_errno = errno;
  if (fclose(f) && !last_errno) last_errno = errno;
}
int64_t rt_clock_now(void) { struct timespec t; clock_gettime(CLOCK_REALTIME, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }
void rt_clock_sleep(int64_t ns) { if (ns > 0) { struct timespec t = {ns / 1000000000, ns % 1000000000}; nanosleep(&t, 0); } }
static int g_argc; static char **g_argv;
int64_t rt_env_argc(void) { return g_argc; }
void rt_env_arg(Str *o, int64_t i) { Str s = {g_argv[i], strlen(g_argv[i])}; rt_str_copy(o, &s); }
int64_t rt_env_has(Str *k) { char *c = cstr(k); int64_t r = getenv(c) != 0; free(c); return r; }
void rt_env_get(Str *o, Str *k) { char *c = cstr(k), *v = getenv(c); free(c); Str s = {v ? v : "", v ? strlen(v) : 0}; rt_str_copy(o, &s); }
double rt_parse_f64(Str *s) { char *c = cstr(s), *e; double d = strtod(c, &e); last_errno = (*e || e == c) ? EINVAL : 0; free(c); return d; }
int64_t rt_failed(void) { return last_errno != 0; }

// ---- nurseries: one thread per task

typedef struct Task { struct Task *next; pthread_t th; void (*fn)(void *); void *arg; int joined; } Task;
typedef struct { Task *tasks; } Nursery;
static void *task_main(void *t) { ((Task *)t)->fn(((Task *)t)->arg); free(sb); return 0; }
Nursery *rt_nursery_new(void) { Nursery *n = calloc(1, sizeof *n); if (!n) die_oom(); return n; }
Task *rt_spawn(Nursery *n, void (*fn)(void *), void *arg) {
  Task *t = calloc(1, sizeof *t); if (!t) die_oom();
  t->fn = fn; t->arg = arg; t->next = n->tasks; n->tasks = t;
  int e = pthread_create(&t->th, 0, task_main, t);
  if (e) { fprintf(stderr, "cannot start a task: %s\n", strerror(e)); exit(1); }
  return t;
}
void *rt_join(Task *t) { if (!t->joined) { pthread_join(t->th, 0); t->joined = 1; } return t->arg; }
void rt_nursery_end(Nursery *n) {
  for (Task *t = n->tasks; t; t = t->next) rt_join(t);
  for (Task *t = n->tasks; t;) { Task *k = t->next; free(t->arg); free(t); t = k; }
  free(n);
}

// ---- tests: property inputs come from a recorded sequence of choices, and shrinking edits that sequence

enum { MAXC = 8192 };
static uint64_t choice[MAXC], best[MAXC]; static int nchoice, pos_; static int replay; static uint64_t rng = 0x9E3779B97F4A7C15u;
static int verbose_args;
static uint64_t rnd(void) { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; return rng; }
static uint64_t draw(uint64_t fresh) {
  if (pos_ >= MAXC) return 0;
  if (replay) return pos_ < nchoice ? choice[pos_++] : (pos_++, 0);
  choice[pos_++] = fresh; nchoice = pos_; return fresh;
}
int64_t rt_gen_below(int64_t n) { return draw(rnd() % n) % n; }
int64_t rt_gen_more(void) { return draw(rnd() % 8 ? 1 : 0) != 0; }
int64_t rt_gen_int(void) {  // zigzag, so small choices are small numbers
  static const int bits[] = {2, 4, 7, 10, 16, 32, 63, 64};
  uint64_t v = rnd() >> (64 - bits[rnd() % 8]); v = draw(v); return (int64_t)(v >> 1) ^ -(int64_t)(v & 1);
}
double rt_gen_f64(void) { int64_t a = rt_gen_int() % 1000000, b = rt_gen_below(8); return a + b / 8.0; }
int64_t rt_gen_char(void) { static const char s[] = "abcxyz019 _-.,\"\n"; int64_t k = rt_gen_below(20); return k < 16 ? s[k] : k == 16 ? 0xE9 : k == 17 ? 0x4E2D : k == 18 ? 0x1F4A7 : 'A'; }
void rt_gen_str(Str *o) {
  char b[4096]; int n = 0;
  while (n < 4000 && rt_gen_more()) n += utf8(rt_gen_char(), b + n);
  Str s = {b, n}; rt_str_copy(o, &s);
}
int64_t rt_gen_verbose(void) { return verbose_args; }

typedef struct { const char *name; void (*fn)(void); int64_t property; } Test;
static int run_once(Test *t) {
  jmp_buf j; pos_ = 0;
  if (setjmp(j)) { catcher = 0; current = 0; return 1; }
  catcher = &j; t->fn(); catcher = 0; return 0;
}
static int try_choices(Test *t, uint64_t *c, int n) {
  if (n) memcpy(choice, c, n * sizeof *c);
  nchoice = n; replay = 1; return run_once(t);
}
static void shrink(Test *t) {
  static uint64_t c[MAXC]; int n = nchoice, budget = 4000, again = 1;
  memcpy(best, choice, n * sizeof *best);
  while (again && budget > 0) {
    again = 0;
    for (int w = 8; w > 0; w /= 2)
      for (int i = n - w; i >= 0 && budget > 0; i--, budget--) {
        if (i + w > n) continue;
        memcpy(c, best, i * sizeof *c); memcpy(c + i, best + i + w, (n - i - w) * sizeof *c);
        if (try_choices(t, c, n - w)) { n -= w; memcpy(best, c, n * sizeof *c); again = 1; }
      }
    for (int i = 0; i < n && budget > 0; i++)
      for (uint64_t bit = 0; bit < 2; bit++) {  // integers keep their sign in the low bit, so bisect each sign alone
        uint64_t lo = 0, hi = best[i] >> 1;
        while (budget-- > 0) {
          uint64_t mid = lo + (hi - lo) / 2, v = mid << 1 | bit;
          if (v < best[i]) {
            memcpy(c, best, n * sizeof *c); c[i] = v;
            if (try_choices(t, c, n)) { best[i] = v; hi = mid; again = 1; } else lo = mid + 1;
          } else lo = mid + 1;
          if (lo > hi || (lo == hi && (hi << 1 | bit) >= best[i])) break;
        }
      }
  }
  nchoice = n;
}
int rt_run_tests(Test *t, int64_t n) {
  int bad = 0;
  for (int64_t k = 0; k < n; k++, t++) {
    int failed = 0, runs = t->property ? 200 : 1, i;
    for (i = 0; i < runs && !failed; i++) { replay = 0; nchoice = 0; failed = run_once(t); }
    if (!failed) { printf("ok    %s\n", t->name); continue; }
    bad++;
    if (t->property) {
      shrink(t);
      printf("FAIL  %s  (after %d inputs, shrunk to:)\n", t->name, i);
      verbose_args = 1; int m = nchoice; memcpy(choice, best, m * sizeof *best); nchoice = m; replay = 1; run_once(t); verbose_args = 0;
    } else printf("FAIL  %s\n", t->name);
    printf("      %s\n", failure);
  }
  printf("%lld passed, %d failed\n", (long long)n - bad, bad);
  return bad != 0;
}

extern int water_main(void);
int main(int argc, char **argv) { g_argc = argc; g_argv = argv; int r = water_main(); fflush(stdout); return r; }
