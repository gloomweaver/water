// Runtime for compiled Water programs. Linked into every binary.
// The parts of runtime/rt.c that need no operating system, as in the version in build.water. wasm.c includes this file.
#include <stdatomic.h>

// Heap memory has one owner, which frees it. `own` is the block to free, or 0 for text that lives in the
// program, in an arena or inside another string. A list's `cap` is twice its capacity, plus 1 when it owns its
// heap block.
typedef struct { char *p; int64_t n; char *own; } Str;
typedef struct { char *p; int64_t n, cap; } List;

// ---- memory: a bump arena, or malloc when no arena is selected

typedef struct Chunk { struct Chunk *next; size_t used, size; } Chunk;
typedef struct { Chunk *head; pthread_mutex_t lock; int64_t blocks, bytes; } Arena;
static __thread Arena *current;

// One block of an arena that ended, so that an arena in a loop or a busy function does not ask the system each time.
static __thread Chunk *spare;
#if defined(__SANITIZE_ADDRESS__)
enum { MAX_SPARE = 0 };  // reused memory would hide mistakes from the checker
#else
enum { MAX_SPARE = 1 << 18 };
#endif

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
    Chunk *k = spare;
    if (k && k->size >= size) { spare = 0; size = k->size; }
    else if (!(k = malloc(sizeof(Chunk) + 16 + size))) die_oom();
    k->next = c; k->used = 0; k->size = size;
    current->head = c = k;
  }
  char *p = (char *)(((uintptr_t)(c + 1) + 15) & ~(uintptr_t)15) + c->used;
  c->used += n; current->blocks++; current->bytes += n;
  pthread_mutex_unlock(&current->lock);
  return p;
}
static __thread int arenas;  // how many arenas are open
Arena *rt_arena_new(void) {
  Arena *a = calloc(1, sizeof *a);
  if (!a) die_oom();
  pthread_mutex_init(&a->lock, 0); arenas++;
  return a;
}
void rt_arena_free(Arena *a) {
  arenas--;
  for (Chunk *c = a->head; c;) {
    Chunk *n = c->next;
    if (c->size <= MAX_SPARE && (!spare || spare->size < c->size)) { free(spare); spare = c; } else free(c);
    c = n;
  }
  free(a);
}
int64_t rt_arena_blocks(Arena *a) { return a->blocks; }
int64_t rt_arena_bytes(Arena *a) { return a->bytes; }
int rt_arenas(void) { return arenas != 0; }
Arena *rt_arena_set(Arena *a) { Arena *old = current; current = a; return old; }

// ---- failure

static __thread jmp_buf *catcher;
static __thread char failure[4096];
static int catches;  // how many `catch` are open
// Water functions that C may call until the current calls of C functions return, innermost first
typedef struct Callback { struct Callback *next; int64_t site; void *f; } Callback;
static __thread Callback *callbacks;

static void ct_fail(const char *pos, const char *msg, int64_t n);
static int ct_fd;  // set while the compiler runs this program at compile time

void rt_fail(const char *pos, const char *msg, int64_t n) {
  if (ct_fd) ct_fail(pos, msg, n);
  if (catcher) { snprintf(failure, sizeof failure, "%s: %.*s", pos, (int)n, msg); longjmp(*catcher, 1); }
  fflush(stdout);
  fprintf(stderr, "%s: panic: %.*s\n", pos, (int)n, msg);
  if (catches) fputs("`catch` cannot stop a crash in the browser yet\n", stderr);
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
void rt_bad_lanes(const char *pos, int64_t i, int64_t n, int64_t len) {
  char b[120]; int k = snprintf(b, sizeof b, "a vector of %lld items at position %lld does not fit into a length of %lld", (long long)n, (long long)i, (long long)len);
  rt_fail(pos, b, k);
}
void rt_div_zero(const char *pos) { rt_fail(pos, "division by zero", 16); }
// `kind` is 0 to 3 for a signed integer of 1 to 8 bytes, 4 to 7 for one without a sign, and 8 for a character.
static int show_int(char *o, int64_t v, int64_t kind) { return sprintf(o, kind == 7 ? "%llu" : "%lld", (long long)v); }
static const char *const INT_NAMES[] = {"I8", "I16", "I32", "Int", "U8", "U16", "U32", "U64", "Char"};
// `op` is `+`, `-`, `*` or `/`, and `_` for `-y`.
void rt_overflow(const char *pos, int64_t op, int64_t kind, int64_t x, int64_t y) {
  char b[96], p[24], q[24]; show_int(p, x, kind); show_int(q, y, kind);
  int k = op == '_' ? snprintf(b, sizeof b, "-(%s) does not fit in `%s`", q, INT_NAMES[kind])
                    : snprintf(b, sizeof b, "%s %c %s does not fit in `%s`", p, (int)op, q, INT_NAMES[kind]);
  rt_fail(pos, b, k);
}
void rt_bad_shift(const char *pos, int64_t kind, int64_t n) {
  static const int BITS[] = {8, 16, 32, 64, 8, 16, 32, 64};
  char b[96], p[24]; show_int(p, n, kind); int k = snprintf(b, sizeof b, "`%s` has %d bits, so it cannot be shifted by %s", INT_NAMES[kind], BITS[kind], p);
  rt_fail(pos, b, k);
}
// Before the message about a place that a list does not have: whether the sum that gave the place fits at all
void rt_sum_fits(const char *pos, int64_t op, int64_t x, int64_t y) {
  int64_t r; if (op == '-' ? __builtin_sub_overflow(x, y, &r) : __builtin_add_overflow(x, y, &r)) rt_overflow(pos, op, 3, x, y);
}
// A number of the kind `from` that is not in the range of `kind`
void rt_unfit(const char *pos, int64_t kind, int64_t from, int64_t v) {
  char b[64], p[24]; show_int(p, v, from);
  rt_fail(pos, b, snprintf(b, sizeof b, "%s does not fit in `%s`", p, INT_NAMES[kind]));
}

// ---- strings

static Str new_str(int64_t n) {
  if (!n) return (Str){"", 0, 0};
  char *p = rt_alloc(n); return (Str){p, n, current ? 0 : p};
}
void rt_str_concat(Str *o, Str *a, Str *b) {
  Str r = new_str(a->n + b->n);
  memcpy(r.p, a->p, a->n); memcpy(r.p + a->n, b->p, b->n); *o = r;
}
void rt_str_join(Str *o, Str **all, int64_t k) {
  int64_t n = 0; for (int64_t i = 0; i < k; i++) n += all[i]->n;
  Str r = new_str(n); char *p = r.p; for (int64_t i = 0; i < k; i++) { memcpy(p, all[i]->p, all[i]->n); p += all[i]->n; }
  *o = r;
}
void rt_str_copy(Str *o, Str *a) { Str r = new_str(a->n); memcpy(r.p, a->p, a->n); *o = r; }
void rt_str_drop(Str *s) { if (s->own) free(s->own); }
// `s` gets a copy of `b`, which may be a part of it. The memory that it has is used again if it fits.
void rt_str_set(Str *s, Str *b) {
  size_t n = b->n, have = s->own ? SIZE_OF(s->own) : 0;
  if (n && have >= n && have / 4 <= n + 64) { memmove(s->own, b->p, n); s->p = s->own; s->n = n; return; }
  Str r; rt_str_copy(&r, b); rt_str_drop(s); *s = r;
}
// `s` becomes `b`, which is a part of it. The memory stays, unless most of it would be for nothing.
void rt_str_cut(Str *s, Str *b) {
  if (s->own && SIZE_OF(s->own) / 4 > (size_t)b->n + 64) { rt_str_set(s, b); return; }
  s->p = b->p; s->n = b->n;
}
// The `leave` functions move what is in an arena to the heap. They run with no arena selected.
void rt_str_leave(Str *s) { if (!s->own) rt_str_copy(s, s); }
void rt_str_append(Str *s, Str *b) {  // `b` may be part of `s`
  if (!b->n) return;
  if (!s->own || s->p != s->own) { Arena *a = current; current = 0; Str r; rt_str_concat(&r, s, b); rt_str_drop(s); *s = r; current = a; return; }
  int inside = b->p >= s->p && b->p < s->p + s->n; int64_t at = inside ? b->p - s->p : 0, n = b->n;
  char *p = realloc(s->own, s->n + n); if (!p) die_oom();
  memcpy(p + s->n, inside ? p + at : b->p, n); s->p = s->own = p; s->n += n;
}
// Short pieces are the usual case, and a call for each of them would take longer than the copying.
static inline char *put_piece(char *w, const char *p, size_t n) {
  if (n > 16) memcpy(w, p, n);
  else if (n >= 8) { uint64_t a, b; memcpy(&a, p, 8); memcpy(&b, p + n - 8, 8); memcpy(w, &a, 8); memcpy(w + n - 8, &b, 8); }
  else if (n >= 4) { uint32_t a, b; memcpy(&a, p, 4); memcpy(&b, p + n - 4, 4); memcpy(w, &a, 4); memcpy(w + n - 4, &b, 4); }
  else if (n) { char a = p[0], b = p[n / 2], c = p[n - 1]; w[0] = a; w[n / 2] = b; w[n - 1] = c; }
  return w + n;
}
typedef struct { union { const char *p; int64_t i; }; int64_t n; } Piece;  // `n` is -1 for a number
static int within(Str *s, Piece *a, int64_t k) {
  for (int64_t i = 0; i < k; i++) if (a[i].n > 0 && a[i].p >= s->p && a[i].p < s->p + s->n) return 1;
  return 0;
}
// Adds texts and numbers at the end of `s`. They may be parts of `s`.
void rt_str_add(Str *s, Piece *a, int64_t k) {
  size_t need = s->n; char *old = 0, *p = s->own;
  for (int64_t i = 0; i < k; i++) need += a[i].n < 0 ? 20 : a[i].n;
  if (!p || p != s->p || SIZE_OF(p) < need) {
    size_t more = need / 2;
    if (p && p == s->p && !within(s, a, k)) { p = realloc(p, need + more); if (!p) die_oom(); }
    else { old = p; p = malloc(need + more + 1); if (!p) die_oom(); memcpy(p, s->p, s->n); }
  }
  char *w = p + s->n;
  for (int64_t i = 0; i < k; i++) {
    if (a[i].n >= 0) { w = put_piece(w, a[i].p, a[i].n); continue; }
    char b[20], *d = b + 20; int64_t v = a[i].i; uint64_t u = v < 0 ? -(uint64_t)v : (uint64_t)v;
    do *--d = '0' + u % 10; while (u /= 10);
    if (v < 0) *--d = '-';
    w = put_piece(w, d, b + 20 - d);
  }
  s->p = s->own = p; s->n = w - p; free(old);
}
int64_t rt_str_find(Str *a, Str *b) {
  if (!b->n) return 0;
  char *r = !a->n ? 0 : b->n == 1 ? memchr(a->p, b->p[0], a->n) : memmem(a->p, a->n, b->p, b->n);
  return r ? r - a->p : -1;
}
int64_t rt_str_eq(Str *a, Str *b) { return a->n == b->n && !memcmp(a->p, b->p, a->n); }
int64_t rt_str_cmp(Str *a, Str *b) {
  int64_t n = a->n < b->n ? a->n : b->n; int c = memcmp(a->p, b->p, n);
  return c ? c : (a->n > b->n) - (a->n < b->n);
}

// ---- lists

static void list_set(List *l, char *p, int64_t cap) { l->p = p; l->cap = cap * 2 + !current; }
static void list_free(List *l) { if (l->cap & 1) free(l->p); }
void rt_list_drop(List *l) { list_free(l); }
// Empties a list whose items own nothing. It keeps its memory for the next items, but gives a large block back.
enum { KEEP_LIST = 4096 };  // bytes
void rt_list_clear(List *l, int64_t size) {
  if (!(l->cap & 1) || (l->cap >> 1) * size <= KEEP_LIST) { l->n = 0; return; }
  list_free(l); *l = (List){0};
}
void rt_list_new(List *l, int64_t n, int64_t size) { l->n = n; if (n) list_set(l, rt_alloc(n * size), n); else { l->p = 0; l->cap = 0; } }
void rt_list_dup(List *o, List *l, int64_t size) { List r; rt_list_new(&r, l->n, size); if (l->n) memcpy(r.p, l->p, l->n * size); *o = r; }
// Room for `n` items, and for more of them later
static __attribute__((noinline, cold)) void grow(List *l, int64_t n, int64_t size) {
  int64_t cap = l->cap >> 1;
  cap = cap < 4 ? 4 : cap * 2;
  if (cap < n) cap = n;
  if (!current && l->cap & 1) { char *p = realloc(l->p, cap * size); if (!p) die_oom(); list_set(l, p, cap); return; }
  char *p = rt_alloc(cap * size);
  if (l->n) memcpy(p, l->p, l->n * size);
  list_free(l); list_set(l, p, cap);
}
// Small enough to become part of the loop that calls it.
void rt_grow(List *l, int64_t size) { if (l->n >= l->cap >> 1) grow(l, l->n + 1, size); }
// The items of `v` behind those of `l`. If they move, only the memory of the list `v` is left.
void rt_list_append(List *l, List *v, int64_t size, int64_t moves) {
  int64_t n = l->n + v->n;
  if (n > l->cap >> 1) grow(l, n, size);
  if (v->n) memcpy(l->p + l->n * size, v->p, v->n * size);
  l->n = n;
  if (moves) list_free(v);
}
void rt_list_swap(const char *pos, List *l, int64_t i, int64_t j, int64_t size) {
  if ((uint64_t)i >= (uint64_t)l->n) rt_oob(pos, i, l->n);
  if ((uint64_t)j >= (uint64_t)l->n) rt_oob(pos, j, l->n);
  char *a = l->p + i * size, *b = l->p + j * size, t[64];
  while (size > 0) { int64_t k = size < 64 ? size : 64; memcpy(t, a, k); memmove(a, b, k); memcpy(b, t, k); a += k; b += k; size -= k; }
}
// Struct of arrays: column k starts at capacity * offs[k]. The capacity is a multiple of 8, so columns stay aligned.
void rt_soa_grow(List *l, int64_t *sizes, int64_t cols) {
  int64_t old = l->cap >> 1;
  if (l->n < old) return;
  int64_t cap = old ? old * 2 : 8, total = 0;
  for (int64_t k = 0; k < cols; k++) total += sizes[k];
  char *p = rt_alloc(cap * total);
  for (int64_t k = 0, o = 0; k < cols; o += sizes[k++])
    if (l->n) memcpy(p + cap * o, l->p + old * o, l->n * sizes[k]);
  list_free(l); list_set(l, p, cap);
}
void rt_soa_dup(List *o, List *l, int64_t total) {
  int64_t cap = l->cap >> 1; List r = {0, l->n, 0};
  if (cap) { list_set(&r, rt_alloc(cap * total), cap); memcpy(r.p, l->p, cap * total); }
  *o = r;
}

void rt_list_leave(List *l, int64_t size) { if (!(l->cap & 1)) rt_list_dup(l, l, size); }
void rt_soa_leave(List *l, int64_t total) { if (!(l->cap & 1)) rt_soa_dup(l, l, total); }

// ---- floats to integers: numbers that do not fit give the nearest one that does, and a NaN gives 0

int64_t rt_dtosi(double x) { return x != x ? 0 : x >= 0x1p63 ? INT64_MAX : x < -0x1p63 ? INT64_MIN : (int64_t)x; }
uint64_t rt_dtoui(double x) { return !(x > 0) ? 0 : x >= 0x1p64 ? UINT64_MAX : (uint64_t)x; }
int64_t rt_stosi(float x) { return rt_dtosi(x); }
uint64_t rt_stoui(float x) { return rt_dtoui(x); }

// ---- vectors and bits, for the backend that has neither

int64_t rt_ctz(uint64_t x) { return x ? __builtin_ctzll(x) : 64; }
int64_t rt_clz(uint64_t x) { return x ? __builtin_clzll(x) : 64; }
int64_t rt_popcnt(uint64_t x) { return __builtin_popcountll(x); }
#define LANES(k, elem, arg, mask) \
  typedef elem V##k __attribute__((vector_size(16), aligned(1), may_alias)); \
  typedef mask M##k __attribute__((vector_size(16), aligned(1), may_alias)); \
  void rt_splat_##k(V##k *r, arg x) { for (int i = 0; i < (int)(16 / sizeof(elem)); i++) (*r)[i] = x; } \
  void rt_vadd_##k(V##k *r, V##k *a, V##k *b) { *r = *a + *b; } \
  void rt_vsub_##k(V##k *r, V##k *a, V##k *b) { *r = *a - *b; } \
  void rt_vmul_##k(V##k *r, V##k *a, V##k *b) { *r = *a * *b; } \
  void rt_vceq_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a == *b); }
#define INTS(k, elem, arg, mask) LANES(k, elem, arg, mask) \
  void rt_vshr_##k(V##k *r, V##k *a, uint32_t n) { *r = *a >> (elem)(n & (8 * sizeof(elem) - 1)); } \
  void rt_vsar_##k(M##k *r, M##k *a, uint32_t n) { *r = *a >> (mask)(n & (8 * sizeof(elem) - 1)); } \
  void rt_vcult_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a < *b); } \
  void rt_vcslt_##k(M##k *r, M##k *a, M##k *b) { *r = (M##k)(*a < *b); } \
  int32_t rt_vbits_##k(M##k *a) { int32_t r = 0; for (int i = 0; i < (int)(16 / sizeof(elem)); i++) r |= ((*a)[i] < 0) << i; return r; }
#define FLOATS(k, elem, mask) LANES(k, elem, elem, mask) \
  void rt_vdiv_##k(V##k *r, V##k *a, V##k *b) { *r = *a / *b; } \
  void rt_vclt_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a < *b); } \
  void rt_vcle_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a <= *b); }
INTS(b, uint8_t, uint32_t, int8_t) INTS(h, uint16_t, uint32_t, int16_t) INTS(w, uint32_t, uint32_t, int32_t) INTS(l, uint64_t, uint64_t, int64_t)
FLOATS(s, float, int32_t) FLOATS(d, double, int64_t)
typedef uint8_t Bytes __attribute__((vector_size(16)));
Bytes rt_table(Bytes t, Bytes i) { return (Bytes)__builtin_wasm_swizzle_i8x16((__attribute__((vector_size(16))) signed char)t, (__attribute__((vector_size(16))) signed char)(i & 15)); }
void rt_vat(Vb *r, Vb *t, Vb *i) { *r = rt_table(*t, *i); }
void rt_vand(Vl *r, Vl *a, Vl *b) { *r = *a & *b; }
void rt_vor(Vl *r, Vl *a, Vl *b) { *r = *a | *b; }
void rt_vxor(Vl *r, Vl *a, Vl *b) { *r = *a ^ *b; }
void rt_vnot(Vl *r, Vl *a) { *r = ~*a; }
int32_t rt_vany(Vl *a) { return ((*a)[0] | (*a)[1]) != 0; }

// ---- hashes for maps. A map's seed differs in each run, so that nobody can choose keys that collide.

static inline uint64_t mix(uint64_t a, uint64_t b) { __uint128_t r = (__uint128_t)a * b; return (uint64_t)r ^ (uint64_t)(r >> 64); }
static inline uint64_t load64(const char *p) { uint64_t v; memcpy(&v, p, 8); return v; }
static inline uint64_t load32(const char *p) { uint32_t v; memcpy(&v, p, 4); return v; }
static const uint64_t K0 = 0xa0761d6478bd642fu, K1 = 0xe7037ed1a0b428dbu, K2 = 0x8ebc6af09c88c6e3u;
uint64_t rt_hash_int(uint64_t h, uint64_t x) { return mix(h ^ K0, x ^ K1) ^ K2; }
uint64_t rt_hash_str(uint64_t h, Str *s) {
  const char *p = s->p; int64_t n = s->n; uint64_t a = 0, b = 0;
  for (h ^= K0; n > 16; p += 16, n -= 16) h = mix(load64(p) ^ K1, load64(p + 8) ^ h);
  if (n >= 8) { a = load64(p); b = load64(p + n - 8); }
  else if (n >= 4) { a = load32(p); b = load32(p + n - 4); }
  else if (n > 0) a = (uint64_t)(unsigned char)p[0] << 16 | (uint64_t)(unsigned char)p[n / 2] << 8 | (unsigned char)p[n - 1];
  return mix(K1 ^ (uint64_t)s->n, mix(a ^ K1, b ^ h) ^ K2);
}
uint64_t rt_random(void);
// Zero at compile time, where the same source must give the same program.
int64_t rt_map_seed(void) {
  static _Atomic uint64_t seed;
  if (ct_fd) return 0;
  uint64_t s = seed;
  if (s) return s;
  s = rt_random();
  uint64_t none = 0; s |= 1;
  return atomic_compare_exchange_strong(&seed, &none, s) ? s : none;
}

// ---- function values: code and captured variables

typedef struct Env { struct { void (*drop)(struct Env *); void (*copy)(struct Env *, struct Env *); int64_t size; } *type; int64_t heap; } Env;
typedef struct { void *code; Env *env; } Fn;
Env *rt_env_new(void *type, int64_t size) { Env *e = rt_alloc(size); e->type = type; e->heap = !current; return e; }
void rt_fn_drop(Fn *f) { Env *e = f->env; if (!e) return; e->type->drop(e); if (e->heap) free(e); }
void rt_fn_copy(Fn *o, Fn *f) {
  Fn r = *f;
  if (f->env) { r.env = rt_env_new(f->env->type, f->env->type->size); f->env->type->copy(r.env, f->env); }
  *o = r;
}
void rt_fn_leave(Fn *f) { Fn r; rt_fn_copy(&r, f); rt_fn_drop(f); *f = r; }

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
static void show_part(uint64_t v, uint64_t one, const char *unit) {
  rt_show_uint(v / one);
  uint64_t rest = v % one;
  if (rest) { put(".", 1); while (rest) { one /= 10; char c = '0' + rest / one; put(&c, 1); rest %= one; } }
  put(unit, strlen(unit));
}
// `1h 2m 3.5s`, `250ms` or `-2m`
void rt_show_span(int64_t t) {
  uint64_t v = t < 0 ? -(uint64_t)t : (uint64_t)t;
  if (t < 0) put("-", 1);
  if (!v) { put("0s", 2); return; }
  if (v < 1000) { show_part(v, 1, "ns"); return; }
  if (v < 1000000) { show_part(v, 1000, "us"); return; }
  if (v < 1000000000) { show_part(v, 1000000, "ms"); return; }
  uint64_t h = v / 3600000000000, m = v / 60000000000 % 60, s = v % 60000000000;
  if (h) { show_part(h, 1, "h"); if (m || s) put(" ", 1); }
  if (m) { show_part(m, 1, "m"); if (s) put(" ", 1); }
  if (s) show_part(s, 1000000000, "s");
}
void rt_show_bool(int64_t v) { rt_show_lit(v ? "true" : "false"); }
// The shortest text that gives the same number back. Exponents only for very large and small numbers.
static void show_float(double v, int is32) {
  if (v != v) { put("nan", 3); return; }
  if (v < 0 || (v == 0 && signbit(v))) { put("-", 1); v = -v; }
  if (v == 0) { put("0.0", 3); return; }
  if (isinf(v)) { put("inf", 3); return; }
  // Mostly a whole number with a few digits, divided by a power of ten. Both are exact, so the quotient is rounded just as `strtod` does it.
  if (!is32 && v >= 1e-3) for (int64_t one = 1; v * one < 1e15; one *= 10) {
    int64_t m = v * one + 0.5;
    if ((double)m / one == v) { show_part(m, one, m % one ? "" : ".0"); return; }
  }
  // If any text with up to 15 digits gives the number back (6 for 32 bits), the one with 15 is the same with zeros behind it. Very small
  // numbers are less precise, so they start with one digit.
  char b[40], d[20]; int n = 0, e;
  for (int p = v < (is32 ? __FLT_MIN__ : __DBL_MIN__) ? 0 : is32 ? 5 : 14; p < 17; p++) { snprintf(b, sizeof b, "%.*e", p, v); if (is32 ? strtof(b, 0) == (float)v : strtod(b, 0) == v) break; }
  for (char *p = b; *p != 'e'; p++) if (*p != '.') d[n++] = *p;
  while (n > 1 && d[n - 1] == '0') n--;
  e = atoi(strchr(b, 'e') + 1);
  if (e < -5 || e > 16) { put(d, 1); put(".", 1); if (n > 1) put(d + 1, n - 1); else put("0", 1); put(b, snprintf(b, sizeof b, "e%d", e)); return; }
  if (e < 0) { put("0.", 2); for (int i = -1; i > e; i--) put("0", 1); put(d, n); return; }
  for (int i = 0; i <= e; i++) put(i < n ? d + i : "0", 1);
  put(".", 1); if (n > e + 1) put(d + e + 1, n - e - 1); else put("0", 1);
}
void rt_show_f64(double v) { show_float(v, 0); }
void rt_show_f32(double v) { show_float(v, 1); }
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
void rt_show_end(Str *o) { Str r = new_str(sn); if (sn) memcpy(r.p, sb, sn); *o = r; }
void rt_show_add(Str *s) { Str b = {sb, sn, 0}; rt_str_append(s, &b); }
void rt_show_print(void) { put("\n", 1); fwrite(sb, 1, sn, stdout); }
void rt_io_print(Str *s) { flockfile(stdout); fwrite(s->p, 1, s->n, stdout); putchar('\n'); funlockfile(stdout); }
void rt_io_eprint(Str *s) { fflush(stdout); flockfile(stderr); fwrite(s->p, 1, s->n, stderr); fputc('\n', stderr); funlockfile(stderr); }
void rt_show_eprint(void) { fflush(stdout); put("\n", 1); fwrite(sb, 1, sn, stderr); }
void rt_show_crash(const char *pos) { put("", 1); rt_fail(pos, sb, sn - 1); }
void rt_show_fail(const char *pos) { rt_show_crash(pos); }


// ---- channels: a ring buffer that tasks share. A Water value is a handle, and the last one frees the channel.

typedef struct Chan {
  _Atomic int64_t handles; int64_t arc;  // one more than the size of the value of an `Arc`, and 0 in a channel
  pthread_mutex_t lock; pthread_cond_t not_full, not_empty;
  _Atomic int64_t word;  // for AtomicInt
  int closed; int64_t cap, head, n, size; void (*drop)(void *); char *slots;
} Chan;
enum { CHAN_OK, CHAN_CLOSED, CHAN_FULL, CHAN_EMPTY = CHAN_FULL };
static __thread int chan_state;  // of the last recv
void rt_chan_new(Chan **o, const char *pos, int64_t cap, int64_t size, void (*drop)(void *)) {
  if (cap < 1) { char b[80]; rt_fail(pos, b, snprintf(b, sizeof b, "a channel needs a capacity of at least 1, not %lld", (long long)cap)); }
  int64_t bytes; Chan *c = calloc(1, sizeof *c);
  if (!c || __builtin_mul_overflow(cap, size, &bytes) || !(c->slots = malloc(bytes ? bytes : 1))) die_oom();
  c->handles = 1; c->cap = cap; c->size = size; c->drop = drop;
  pthread_mutex_init(&c->lock, 0); pthread_cond_init(&c->not_full, 0); pthread_cond_init(&c->not_empty, 0);
  *o = c;
}
// The value of an `Arc`. Its handles are those of channels.
typedef struct { _Atomic int64_t handles; int64_t arc; _Alignas(8) void (*drop)(void *); _Alignas(8) int64_t none; char value[]; } Arc;
_Static_assert(__builtin_offsetof(Arc, value) == 32, "the compiler counts on this place");
static Arc *arc_alloc(int64_t size, void (*drop)(void *)) { Arc *c = malloc(sizeof *c + size); if (!c) die_oom(); c->handles = 1; c->arc = size + 1; c->drop = drop; return c; }
void rt_arc_new(Chan **o, void *v, int64_t size, void (*drop)(void *)) { Arc *c = arc_alloc(size, drop); memcpy(c->value, v, size); *o = (Chan *)c; }
int64_t rt_arc_same(Chan **a, Chan **b) { return *a == *b; }
void rt_arc_own(Chan **a, void (*copy)(void *, void *), Chan **old) {
  Arc *c = (Arc *)*a; *old = 0; if (c->handles == 1) return;
  Arc *n = arc_alloc(c->arc - 1, c->drop);
  if (c->drop) { Arena *arena = rt_arena_set(0); copy(n->value, c->value); rt_arena_set(arena); } else memcpy(n->value, c->value, c->arc - 1);
  *a = (Chan *)n; *old = (Chan *)c;
}
void rt_chan_copy(Chan **o, Chan **a) { Chan *c = *a; if (c) c->handles++; *o = c; }
void rt_chan_drop(Chan **a) {
  Chan *c = *a;
  if (!c || --c->handles) return;
  if (c->arc) { Arc *v = (Arc *)c; if (v->drop) v->drop(v->value); free(v); return; }
  if (c->drop) for (int64_t i = 0; i < c->n; i++) c->drop(c->slots + (c->head + i) % c->cap * c->size);
  pthread_mutex_destroy(&c->lock); pthread_cond_destroy(&c->not_full); pthread_cond_destroy(&c->not_empty);
  free(c->slots); free(c);
}
#ifdef ALONE
static void make_room(Chan *c), leave(void), back(void), arrive(void);
#else
static void arrive(void) {}
#endif
// Where the program opened the lock whose function runs. Such a function never waits.
static Str *held;
static void may_wait(const char *what) {
  if (!held) return;
  char b[160], at[600]; snprintf(at, sizeof at, "%.*s", (int)held->n, held->p); held = 0;
  rt_fail(at, b, snprintf(b, sizeof b, "%s, and the function that opens this lock must not: take what you need out of the lock first", what));
}
// Moves the value at `v` into the channel, unless the result is not CHAN_OK.
int64_t rt_chan_send(Chan **a, void *v, int64_t wait) {
  if (wait) may_wait("`send` can wait");
  Chan *c = *a; int r = CHAN_OK;
  pthread_mutex_lock(&c->lock);
#ifdef ALONE
  if (wait && !c->closed && c->n == c->cap) make_room(c);
#endif
  arrive(); while (wait && !c->closed && c->n == c->cap) pthread_cond_wait(&c->not_full, &c->lock);
  if (c->closed) r = CHAN_CLOSED;
  else if (c->n == c->cap) r = CHAN_FULL;
  else { memcpy(c->slots + (c->head + c->n++) % c->cap * c->size, v, c->size); pthread_cond_signal(&c->not_empty); }
  pthread_mutex_unlock(&c->lock);
  return r;
}
// Leaves zeros when there is no value.
void rt_chan_recv(Chan **a, void *o, int64_t wait) {
  if (wait) may_wait("`recv` can wait");
  Chan *c = *a;
  pthread_mutex_lock(&c->lock);
  arrive(); while (wait && !c->closed && !c->n) pthread_cond_wait(&c->not_empty, &c->lock);
  if (c->n) {
    memcpy(o, c->slots + c->head * c->size, c->size); c->head = (c->head + 1) % c->cap; c->n--;
    chan_state = CHAN_OK; pthread_cond_signal(&c->not_full);
  } else { memset(o, 0, c->size); chan_state = c->closed ? CHAN_CLOSED : CHAN_EMPTY; }
  pthread_mutex_unlock(&c->lock);
}
int64_t rt_chan_state(void) { return chan_state; }
void rt_chan_close(Chan **a) {
  Chan *c = *a;
  pthread_mutex_lock(&c->lock);
  c->closed = 1; pthread_cond_broadcast(&c->not_full); pthread_cond_broadcast(&c->not_empty);
  pthread_mutex_unlock(&c->lock);
}

// No instructions for it here, so `std.crypto` computes it.
int64_t rt_sha256(uint32_t *h, Str *s, uint32_t *k) { (void)h; (void)s; (void)k; return 0; }
int64_t rt_sha512(uint64_t *h, Str *s, uint64_t *k) { (void)h; (void)s; (void)k; return 0; }
int64_t rt_crc32(int64_t sum, void *s) { (void)sum; (void)s; return -1; }
void rt_str_append_bytes(Str *s, List *l) { if (!l->n) return; Piece a = {l->p, l->n}; rt_str_add(s, &a, 1); }

// ---- locks: a channel with one slot, which has the value. Only one task runs at a time and none waits with a lock, so every lock is free. A crash ends
// the program, so none is ever broken.

void rt_lock_new(Chan **o, void *v, int64_t size, void (*drop)(void *)) { rt_chan_new(o, "", 1, size, drop); memcpy((*o)->slots, v, size); (*o)->n = 1; }
// What a changing function makes stays in the lock, so its memory comes from no arena.
void *rt_lock_enter(Arena **around, Chan **a, int64_t changes, Str *at) {
  may_wait("taking another lock can wait");
#ifdef ALONE
  leave(); back();  // here another task of a scheduler written in Water may go first
#endif
  held = at; *around = changes ? rt_arena_set(0) : current; return (*a)->slots;
}
void rt_lock_leave(Arena **around, void *out, void (*drop)(void *)) { (void)out; (void)drop; held = 0; rt_arena_set(*around); }
void rt_lock_set(Chan **a, void *v) {
  may_wait("taking another lock can wait"); Chan *c = *a; Arena *around = rt_arena_set(0);
  if (c->drop) c->drop(c->slots);
  rt_arena_set(around); memcpy(c->slots, v, c->size);
}

int64_t rt_atomic_load(Chan **a) { return (*a)->word; }
int64_t rt_atomic_swap(Chan **a, int64_t v) { return atomic_exchange(&(*a)->word, v); }
int64_t rt_atomic_add(Chan **a, int64_t v) { return atomic_fetch_add(&(*a)->word, v); }
int64_t rt_atomic_cas(Chan **a, int64_t old, int64_t v) { return atomic_compare_exchange_strong(&(*a)->word, &old, v); }


// ---- syntax trees, for macros. Nodes never change, so they are shared freely and never freed.

enum { ID, NUM, STR, CHR, OP, HASHID, PARENS, BRACKETS, BRACES, ANGLES, BLOCK, GROUP, TOP, TEXT, HOLE = 100, SPLICE = 101 };
// `from` says where the text of an atom stands: MADE by a macro, in the source AS_IS, or as a PIECE of a longer text, without quotes and escapes.
enum { MADE, AS_IS, PIECE };
typedef struct Ast { uint32_t kind, file, line, col, mark, from; int64_t n; char *text; struct Ast **kids, *type; } Ast;
static uint32_t mark_, call_mark, call_file, call_line, call_col;

static Ast *node(uint32_t kind, int64_t n) {
  Ast *a = calloc(1, sizeof *a); if (!a) die_oom();
  a->kind = kind; a->file = call_file; a->line = call_line; a->col = call_col; a->n = n;
  if (kind >= PARENS && !(a->kids = calloc(n + 1, sizeof(Ast *)))) die_oom();
  return a;
}
static Ast *atom(uint32_t kind, const char *p, int64_t n) {
  Ast *a = node(kind, n); a->text = malloc(n + 1); if (!a->text) die_oom();
  memcpy(a->text, p, n); a->text[n] = 0; a->mark = mark_; return a;
}
static uint32_t u32(char **p) { uint32_t v; memcpy(&v, *p, 4); *p += 4; return v; }
static Ast *decode(char **p) {
  uint32_t k = u32(p), f = u32(p), l = u32(p), c = u32(p), m = u32(p), n = u32(p); Ast *a;
  if (k < PARENS) { a = atom(k, *p, n); *p += n; }
  else { a = node(k, k >= HOLE ? 0 : n); if (k >= HOLE) a->n = n; else for (uint32_t i = 0; i < n; i++) a->kids[i] = decode(p); }
  if (k == TEXT) for (uint32_t i = 0; i < n; i++) if (a->kids[i]->n == 1 && a->kids[i]->kind == GROUP && a->kids[i]->kids[0]->from) a->kids[i]->kids[0]->from = PIECE;
  a->file = f; a->line = l; a->col = c; a->mark = m; a->from = m ? MADE : AS_IS; return a;
}
// After the arguments: how many types there are, the types, and for each node of the last argument which one it has, or 0
static void decode_types(char **p, Ast **types, Ast *a) {
  uint32_t k = u32(p); if (k) a->type = types[k - 1];
  if (a->kind >= PARENS) for (int64_t i = 0; i < a->n; i++) decode_types(p, types, a->kids[i]);
}
static void w32(uint32_t v) { put((char *)&v, 4); }
static void encode(Ast *a) {
  w32(a->kind); w32(a->file); w32(a->line); w32(a->col); w32(a->mark); w32(a->n);
  if (a->kind < PARENS) put(a->text, a->n); else for (int64_t i = 0; i < a->n; i++) encode(a->kids[i]);
}
static Ast *one(Ast *a) { while ((a->kind == BLOCK || a->kind == GROUP) && a->n == 1) a = a->kids[0]; return a; }
static Ast *wrap(uint32_t kind, Ast *a) { Ast *b = node(kind, 1); b->kids[0] = a; b->file = a->file; b->line = a->line; b->col = a->col; return b; }
static Ast *as_group(Ast *a) { while (a->kind == BLOCK && a->n == 1) a = a->kids[0]; return a->kind == GROUP ? a : wrap(GROUP, a); }
// A tree in the middle of a line. Several nodes act as if they were in parentheses, and several statements as their last value.
static Ast *in_line(Ast *a) { Ast *b = one(a); if (b->kind == GROUP) return wrap(PARENS, b); if (b->kind != BLOCK) return b;
  Ast *c = node(BLOCK, b->n); memcpy(c->kids, b->kids, b->n * sizeof(Ast *)); c->file = b->file; c->line = b->line; c->col = b->col; c->mark = b->mark ? b->mark : 1; return wrap(PARENS, wrap(GROUP, c)); }

typedef struct { Ast **v; int64_t n, cap; } Kids;
static void add(Kids *k, Ast *a) { if (k->n == k->cap) { k->cap = k->cap * 2 + 8; k->v = realloc(k->v, k->cap * sizeof(Ast *)); if (!k->v) die_oom(); } k->v[k->n++] = a; }
static void add_lines(Kids *k, Ast *a) { if (a->kind == BLOCK) for (int64_t i = 0; i < a->n; i++) add(k, a->kids[i]); else add(k, as_group(a)); }
// Holes hold an Ast *, splices a List of them.
static Ast *fill(Ast *t, void **holes) {
  if (t->kind < PARENS) { Ast *a = atom(t->kind, t->text, t->n); return a; }
  Kids k = {0};
  for (int64_t i = 0; i < t->n; i++) {
    Ast *c = t->kids[i];
    if (c->kind == GROUP && c->n == 1 && c->kids[0]->kind >= HOLE) {  // alone on a line, or alone between commas
      Ast *h = c->kids[0]; int block = t->kind == BLOCK;
      if (h->kind == HOLE) { if (block) add_lines(&k, holes[h->n]); else add(&k, as_group(holes[h->n])); }
      else { List *l = holes[h->n]; for (int64_t j = 0; j < l->n; j++) { Ast *a = ((Ast **)l->p)[j]; if (block) add_lines(&k, a); else add(&k, as_group(a)); } }
    } else if (c->kind == HOLE) add(&k, in_line(holes[c->n]));
    else if (c->kind == SPLICE) { List *l = holes[c->n]; for (int64_t j = 0; j < l->n; j++) add(&k, in_line(((Ast **)l->p)[j])); }
    else add(&k, fill(c, holes));
  }
  Ast *a = node(t->kind, 0); a->n = k.n; a->mark = mark_; if (k.n) a->kids = k.v; return a;
}
Ast *rt_quote(char *t, void **holes) { return fill(decode(&t), holes); }
Ast *rt_ast_int(int64_t v) {
  char b[32];
  if (v >= 0) return atom(NUM, b, snprintf(b, sizeof b, "%lld", (long long)v));
  Ast *g = node(GROUP, 2); g->kids[0] = atom(OP, "-", 1); g->kids[1] = atom(NUM, b, snprintf(b, sizeof b, "%llu", 0ULL - (unsigned long long)v)); return g;
}
Ast *rt_ast_bool(int64_t v) { return v ? atom(ID, "true", 4) : atom(ID, "false", 5); }
// A brace in the source of a string would open a hole.
Ast *rt_ast_str(Str *v) {
  sn = 0; rt_show_strq(v);
  char *b = malloc(4 * sn + 1), *w = b; if (!b) die_oom();
  for (uint32_t i = 0; i < sn; i++) if (sb[i] == '{' || sb[i] == '}') w += sprintf(w, "\\x%02x", sb[i]); else *w++ = sb[i];
  Ast *a = atom(STR, b, w - b); free(b); return a;
}
Ast *rt_ast_ident(const char *pos, Str *v, int64_t at_call) {
  int ok = v->n > 0; for (int64_t i = 0; i < v->n; i++) { char c = v->p[i]; ok &= c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (i && c >= '0' && c <= '9'); }
  if (!ok) { char b[160]; rt_fail(pos, b, snprintf(b, sizeof b, "not an identifier: \"%.*s\"", v->n > 99 ? 99 : (int)v->n, v->p)); }
  Ast *a = atom(ID, v->p, v->n); if (at_call) a->mark = call_mark; return a;
}
Ast *rt_ast_list(int64_t kind, List *l) {
  Kids k = {0};
  for (int64_t i = 0; i < l->n; i++) {
    Ast *a = ((Ast **)l->p)[i];
    if (kind == BLOCK) add_lines(&k, a);
    else if (kind != GROUP) add(&k, as_group(a));
    else add(&k, a->kind == BLOCK && i && i == l->n - 1 ? a : in_line(a));  // a line can end in a block
  }
  Ast *a = node(kind, 0); a->n = k.n; if (k.n) a->kids = k.v; return a;
}
int64_t rt_ast_len(Ast *a) { while (a->kind == GROUP && a->n == 1 && a->kids[0]->kind >= PARENS) a = a->kids[0]; return a->kind < PARENS ? 0 : a->n; }
static void ast_fail(const char *pos, const char *what) { rt_fail(pos, what, strlen(what)); }
Ast *rt_ast_at(const char *pos, Ast *a, int64_t i) {
  while (a->kind == GROUP && a->n == 1 && a->kids[0]->kind >= PARENS) a = a->kids[0];
  int64_t n = a->kind < PARENS ? 0 : a->n; if (i < 0 || i >= n) rt_oob(pos, i, n); return a->kids[i];
}
void rt_ast_groups(List *o, const char *pos, Ast *a) {
  a = a->kind == GROUP ? one(a) : a;
  if (a->kind < PARENS || a->kind == GROUP) ast_fail(pos, "only a block or brackets hold groups");
  o->n = a->n; o->cap = 0; o->p = (char *)a->kids;
}
Ast *rt_ast_block(const char *pos, Ast *a) {
  if (a->kind == BLOCK) return a;
  if (a->kind == GROUP && a->n && a->kids[a->n - 1]->kind == BLOCK) return a->kids[a->n - 1];
  ast_fail(pos, "this line does not end in a block"); return 0;
}
// The type of a value in a `Typed` argument, or 0
Ast *rt_ast_type(Ast *a) {
  while (!a->type && a->kind == GROUP && a->n == 1) a = a->kids[0];
  return a->type;
}
void rt_ast_kind(Str *o, Ast *a) {
  static char *const names[] = {"ident", "number", "string", "char", "operator", "directive", "parens", "brackets", "braces", "angles", "block", "group", "top", "text"};
  o->p = names[one(a)->kind]; o->n = strlen(o->p); o->own = 0;
}
static uint32_t hexval(const char **p, int max) { uint32_t v = 0; for (int i = 0; i < max; i++) { char c = **p; int d = c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1; if (d < 0) break; v = v * 16 + d; ++*p; } return v; }
void rt_ast_text(Str *o, const char *pos, Ast *a) {
  a = one(a); if (a->kind >= PARENS) ast_fail(pos, "only an atom has text");
  if (a->kind != STR && a->kind != CHR) { o->p = a->text; o->n = a->n; o->own = 0; return; }
  char *b = malloc(a->n + 4), *w = b; if (!b) die_oom();
  for (const char *p = a->text + 1, *e = a->text + a->n - 1; p < e;) {
    if (a->kind == STR && (*p == '{' || *p == '}') && p[1] == *p) p++;
    if (*p != '\\') { *w++ = *p++; continue; }
    p++; char c = *p++;
    if (c == 'n') *w++ = '\n'; else if (c == 'r') *w++ = '\r'; else if (c == 't') *w++ = '\t'; else if (c == '0') *w++ = 0;
    else if (c == 'x') *w++ = hexval(&p, 2); else if (c == 'u') { p++; w += utf8(hexval(&p, 6), w); p++; } else *w++ = c;
  }
  o->p = o->own = b; o->n = w - b;
}
int64_t rt_ast_eq(Ast *a, Ast *b) {
  if (a->kind != b->kind || a->n != b->n) return 0;
  if (a->kind < PARENS) return !memcmp(a->text, b->text, a->n);
  for (int64_t i = 0; i < a->n; i++) if (!rt_ast_eq(a->kids[i], b->kids[i])) return 0;
  return 1;
}
void rt_show_ast(Ast *a) {
  static const char *const names[] = {"parens", "brackets", "braces", "angles", "block", "group", "top", "text"};
  if (a->kind < PARENS) { put(a->text, a->n); return; }
  put("(", 1); rt_show_lit(names[a->kind - PARENS]);
  for (int64_t i = 0; i < a->n; i++) { put(" ", 1); rt_show_ast(a->kids[i]); }
  put(")", 1);
}

// ---- C interop

void rt_show_ptr(void *p) { char b[32]; put(b, p ? snprintf(b, sizeof b, "CPtr(%p)", p) : snprintf(b, sizeof b, "CPtr.null()")); }
typedef struct CText { struct CText *next; char s[]; } CText;
char *rt_c_str(CText **pool, const char *pos, Str *s) {
  static const char m[] = "a string for C cannot contain \"\\0\"";
  if (memchr(s->p, 0, s->n)) rt_fail(pos, m, sizeof m - 1);
  CText *c = malloc(sizeof *c + s->n + 1); if (!c) die_oom();
  memcpy(c->s, s->p, s->n); c->s[s->n] = 0; c->next = *pool; *pool = c; return c->s;
}
void rt_c_free(CText **pool) { for (CText *c = *pool; c;) { CText *n = c->next; free(c); c = n; } *pool = 0; }
// `v` was cut down to `w` for a C parameter. With `signs`, a signed and an unsigned 64-bit type meet.
void rt_fits(const char *pos, int64_t v, int64_t w, int64_t signs) {
  if (v == w && !(signs && v < 0)) return;
  char b[80]; rt_fail(pos, b, snprintf(b, sizeof b, "%lld does not fit in this C parameter", (long long)v));
}
void rt_cb_push(Callback *c, int64_t site, void *f) { *c = (Callback){callbacks, site, f}; callbacks = c; }
void rt_cb_pop(Callback *c) { callbacks = c->next; }
void *rt_cb_find(int64_t site, const char *pos) {
  for (Callback *c = callbacks; c; c = c->next) if (c->site == site) return c->f;
  const char *m = "C called this function after the call that passed it had ended, or from another thread. Only a function that captures nothing can be called then";
  rt_fail(pos, m, strlen(m)); return 0;
}
void rt_null(const char *pos, void *p) { if (!p) rt_fail(pos, "this C pointer is null", 22); }
void rt_bytes_text(Str *o, List *l) { Str s = {l->p, l->n, 0}; rt_str_copy(o, &s); }
void rt_ffi_text(char *p, Str *o) { Str s = {p, strlen(p), 0}; rt_str_copy(o, &s); }
void rt_ffi_bytes(char *p, int64_t n, List *o) { List l = {p, n, 0}; rt_list_dup(o, &l, 1); }

void rt_dump(void *p, int64_t n) { put(p, n); }
void rt_dump_int(int64_t v) { put((char *)&v, 8); }

// ---- values from bytes

static __thread const char *took; static __thread int64_t left, took_room; static __thread int took_ok, took_depth;
void rt_take_from(Str *s, int64_t room) { took = s->p; left = s->n; took_room = room; took_ok = 1; took_depth = 0; }
// Whether the bytes were a value, with nothing after it
int64_t rt_take_ok(void) { return took_ok && !left; }
void rt_take(void *d, int64_t n) {
  if (!took_ok || n > left) { took_ok = 0; memset(d, 0, n); return; }
  memcpy(d, took, n); took += n; left -= n;
}
int64_t rt_take_below(int64_t size, int64_t n) {
  uint64_t v = 0; rt_take(&v, size);
  if (v >= (uint64_t)n) { took_ok = 0; return 0; }
  return v;
}
int64_t rt_take_char(void) {
  int64_t c = rt_take_below(4, 0x110000);
  if (c >= 0xd800 && c < 0xe000) { took_ok = 0; return 0; }
  return c;
}
static int64_t take_len(void) {
  int64_t n; rt_take(&n, 8);
  if (n < 0 || n > left) { took_ok = 0; return 0; }
  return n;
}
void rt_take_str(Str *o) { int64_t n = take_len(); Str r = new_str(n); rt_take(r.p, n); *o = r; }
// An empty list with `n` elements of zeros to fill. `rt_take_up` ends it.
void rt_take_list(List *l, int64_t size) {
  int64_t n = take_len();
  if (++took_depth > 1000 || (size && n > took_room / size)) { took_ok = 0; n = 0; }
  took_room -= n * size;
  List r = {0};
  if (n) grow(&r, n, size);
  if (n) memset(r.p, 0, n * size);
  r.n = n; *l = r;
}
void rt_take_up(void) { took_depth--; }
