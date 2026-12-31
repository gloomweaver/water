// The runtime as a module of its own, for programs that the compiler in the page translates (../../compiler/wasm.water says how the
// two share their memory). The page tells it where the heap starts, behind the data of the program.
//
// Tasks take turns here: one runs until it waits for a channel, sleeps or ends. The browser keeps what a waiting one has in its
// variables, and each has a stack of its own for the rest. If a browser cannot do that, a task runs to its end when somebody waits for
// something, and a full channel gets larger instead of making the sender wait.
#define ALONE
static unsigned long heap_from;
#define HEAP heap_from
#include "wasm.c"

#define EXPORT(name) __attribute__((export_name(#name)))
HOST(start) void host_start(addr task);  // calls `task` below, and comes back when that ends or waits
HOST(park) void host_park(void);  // comes back after `wake`
HOST(wake) void host_wake(void);
HOST(turns) int32_t host_turns(void);  // whether the browser can put a call aside
HOST(sleep) void host_sleep(int64_t ns);

EXPORT(heap) void heap(int32_t from) { heap_from = (unsigned int)from; }
EXPORT(flush) void flush(void) { fflush(stdout); }
int32_t rt_mul_over(int64_t a, int64_t b) { int64_t r; return __builtin_mul_overflow(a, b, &r); }

static inline char *stack_now(void) { char *p; __asm__("global.get __stack_pointer\nlocal.set %0" : "=r"(p)); return p; }
static inline void stack_set(char *p) { __asm__ volatile("local.get %0\nglobal.set __stack_pointer" ::"r"(p)); }
// Others run while `what` does, and leave their own stack and arena behind.
#define AWAY(what) do { char *stack = stack_now(); Arena *arena = current; what; stack_set(stack); current = arena; } while (0)
static void wake(void) { host_wake(); }
void rt_clock_sleep(int64_t ns) { fflush(stdout); if (ns > 0) AWAY(host_sleep(ns)); }

// A stack starts at a multiple of its size, so that a function can see how much is left. The translated ones look.
enum { STACK = 1 << 17 };
static char *stacks;  // unused ones. Each has the address of the next in it.
static char *stack_take(void) {
  if (!stacks) {
    char *p = malloc(9 * STACK); if (!p) die_oom();
    p = (char *)(((uintptr_t)p + STACK - 1) & ~(uintptr_t)(STACK - 1));
    for (int i = 0; i < 8; i++, p += STACK) { *(char **)p = stacks; stacks = p; }
  }
  char *p = stacks; stacks = *(char **)p; return p;
}
typedef struct Scope { int64_t running; } Scope;
typedef struct Task { struct Task *next; Scope *in; void (*run)(Fn *); Fn f; char *stack; } Task;
static Task *first, **behind = &first;  // those that wait for their start, if they cannot take turns
static __attribute__((noinline)) void run(Task *t) { t->run(&t->f); rt_fn_drop(&t->f); t->in->running--; free(t); wake(); }
static __attribute__((noinline)) void park(void) {
  Task *t = first;
  if (!t) { AWAY(host_park()); return; }
  if (!(first = t->next)) behind = &first;
  Arena *arena = current; current = 0; run(t); current = arena;
}
static void make_room(Chan *c) {
  if (host_turns()) return;
  char *p = malloc(c->cap * 2 * c->size + 1); if (!p) die_oom();
  for (int64_t i = 0; i < c->n; i++) memcpy(p + i * c->size, c->slots + (c->head + i) % c->cap * c->size, c->size);
  free(c->slots); c->slots = p; c->head = 0; c->cap *= 2;
}
Scope *rt_scope_new(void) { Scope *s = calloc(1, sizeof *s); if (!s) die_oom(); return s; }
Scope *rt_scope_threads(void) { return rt_scope_new(); }
// What `scope.on_exit` keeps until the block of the scope ends. `tasks` is 0 for a handler.
typedef struct Exit { struct Exit *next; int64_t id; void (*run)(Fn *); Fn f; } Exit;
typedef struct { Scope *tasks; Exit *last; int64_t ids; } Exits;
int64_t rt_on_exit(Exits *s, void (*run)(Fn *), Fn *f) {
  Exit *e = malloc(sizeof *e); if (!e) die_oom();
  Arena *old = rt_arena_set(0); rt_fn_copy(&e->f, f); rt_arena_set(old);
  e->run = run; e->next = s->last; s->last = e; return e->id = ++s->ids;
}
int64_t rt_exit_cancel(Exits *s, int64_t id) {
  Exit **at = &s->last; while (*at && (*at)->id > id) at = &(*at)->next;
  Exit *e = *at; if (!e || e->id != id) return 0;
  *at = e->next; rt_fn_drop(&e->f); free(e); return 1;
}
void rt_scope_end(Exits *s) {
  Scope *t = s->tasks;
  for (;;) {
    // A cleanup may start tasks and register more cleanups.
    while (t && t->running) park();
    Exit *e = s->last; if (!e) break;
    s->last = e->next;
    Arena *old = rt_arena_set(0); e->run(&e->f); rt_fn_drop(&e->f); rt_arena_set(old); free(e);
  }
  free(t);
}
void rt_spawn(Scope *s, void (*run)(Fn *), Fn *f) {
  Task *t = calloc(1, sizeof *t); if (!t) die_oom();
  Arena *old = rt_arena_set(0); rt_fn_copy(&t->f, f); rt_arena_set(old);
  t->run = run; t->in = s; s->running++;
  if (!host_turns()) { *behind = t; behind = &t->next; return; }
  t->stack = stack_take();
  AWAY(host_start(ADDR(t)));
}
EXPORT(task) void task(int32_t at) {
  Task *t = (Task *)(uintptr_t)(uint32_t)at;
  stack_set(t->stack + STACK - 16); current = 0;
  char *stack = t->stack; run(t);
  *(char **)stack = stacks; stacks = stack;
}
