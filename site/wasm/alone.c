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

static inline char *stack_now(void) { char *p; __asm__ volatile("global.get __stack_pointer\nlocal.set %0" : "=r"(p)); return p; }
static inline void stack_set(char *p) { __asm__ volatile("local.get %0\nglobal.set __stack_pointer" ::"r"(p)); }
// Others run while `what` does, and leave their own stack and arena behind.
#define AWAY(what) do { char *stack = stack_now(); Arena *arena = current; struct Task *task = now; what; stack_set(stack); current = arena; now = task; } while (0)
static struct Task *now;  // the one that runs, or 0 in `main`
static void leave(void), back(void);
void rt_clock_sleep(int64_t ns) { fflush(stdout); if (ns > 0) { leave(); AWAY(host_sleep(ns)); back(); } }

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
typedef struct Scope { int64_t running; struct Pool *pool; int owner; } Scope;
typedef struct Task {
  struct Task *next; Scope *in; void (*run)(Fn *); Fn f; char *stack;
  // The rest is for tasks of a scheduler written in Water: where the worker that runs this one sees that it stopped, and what it waits for.
  struct Pool *pool; int64_t id; int started, go, *stopped; void *waits; int64_t place;
} Task;
static Task *first, **behind = &first;  // those that wait for their start, if they cannot take turns

// ---- schedulers written in Water, as in runtime/rt.c. A worker is a task that asks the scheduler, and `rt_pool_run` lets the chosen one go on until that
// waits or ends. So a task of such a scheduler goes on only when what it waited for is there, and then a worker says so.
typedef struct { Task *first, **behind; } Queue;
typedef struct Pool { Queue ready, handed; int64_t told; int closed; int64_t users; } Pool;
static Queue waiters = {0, &waiters.first};
static void queue_add(Queue *q, Task *t) { t->next = 0; *q->behind = t; q->behind = &t->next; }
static Task *queue_take(Queue *q, Task **at) { Task *t = *at; if (t && !(*at = t->next)) q->behind = at; return t; }
static void pool_ready(Task *t) { queue_add(&t->pool->ready, t); host_wake(); }
static void leave(void) { if (now && now->pool) { *now->stopped = 1; host_wake(); } }
// Whoever waits for a channel keeps this place in the line until it gets what it wants, also when it wakes up and somebody else was faster.
static void arrive(void) { static int64_t places; if (now) now->place = ++places; }
static void turn(void) { while (!now->go) AWAY(host_park()); now->go = 0; }
static void back(void) { if (now && now->pool) { pool_ready(now); turn(); } }
Pool *rt_pool_new(int64_t workers) {
  if (workers < 1) rt_fail("std.sched", "a scheduler needs at least one worker", 37);
  if (!host_turns()) { fflush(stdout); fputs("`std.sched` needs a browser that can switch between tasks, and this one cannot\n", stderr); exit(101); }
  Pool *p = calloc(1, sizeof *p); if (!p) die_oom();
  p->ready.behind = &p->ready.first; p->handed.behind = &p->handed.first; p->users = workers; return p;
}
void rt_pool_enter(Pool *p) { (void)p; }
void rt_pool_leave(Pool *p) { if (!--p->users) free(p); }
int64_t rt_pool_take(Pool *p) { Task *t = queue_take(&p->ready, &p->ready.first); if (!t) return -1; queue_add(&p->handed, t); return t->id; }
int64_t rt_pool_told(Pool *p) { return p->told; }
void rt_pool_tell(Pool *p) { p->told++; host_wake(); }
int64_t rt_pool_wait(Pool *p, int64_t told) {
  while (!p->ready.first && !p->closed && p->told == told) AWAY(host_park());
  return p->ready.first || !p->closed;
}
void rt_pool_run(Pool *p, int64_t id) {
  Task **at = &p->handed.first; while (*at && (*at)->id != id) at = &(*at)->next;
  Task *t = queue_take(&p->handed, at); if (!t) rt_fail("std.sched", "the scheduler gave a task that is not ready", 43);
  int stopped = 0; t->stopped = &stopped;
  if (t->started) { t->go = 1; host_wake(); } else { t->started = 1; t->stack = stack_take(); AWAY(host_start(ADDR(t))); }
  while (!stopped) AWAY(host_park());
}

// Tells those who wait for `what`. The others look for themselves whether it is there.
static void wake(void *what, int all) {
  for (Task **at = &waiters.first; *at;) {
    if ((*at)->waits != what) { at = &(*at)->next; continue; }
    pool_ready(queue_take(&waiters, at)); if (!all) break;
  }
  host_wake();
}
static __attribute__((noinline)) void run(Task *t) {
  t->run(&t->f); rt_fn_drop(&t->f); if (t->pool) *t->stopped = 1;
  Scope *s = t->in; free(t); if (!--s->running) wake(s, 1); else host_wake();
}
static __attribute__((noinline)) void park(void *what) {
  if (what && now && now->pool) {
    now->waits = what;
    Task **at = &waiters.first; while (*at && (*at)->place < now->place) at = &(*at)->next;
    if (!(now->next = *at)) waiters.behind = &now->next;
    *at = now; leave(); turn(); return;
  }
  Task *t = first;
  if (!t) { AWAY(host_park()); return; }
  if (!(first = t->next)) behind = &first;
  Arena *arena = current; Task *task = now; current = 0; now = t; run(t); current = arena; now = task;
}
static void make_room(Chan *c) {
  if (host_turns()) return;
  char *p = malloc(c->cap * 2 * c->size + 1); if (!p) die_oom();
  for (int64_t i = 0; i < c->n; i++) memcpy(p + i * c->size, c->slots + (c->head + i) % c->cap * c->size, c->size);
  free(c->slots); c->slots = p; c->head = 0; c->cap *= 2;
}
Scope *rt_scope_threads(void) { Scope *s = calloc(1, sizeof *s); if (!s) die_oom(); return s; }
Scope *rt_scope_new(void) { Scope *s = rt_scope_threads(); if (now) s->pool = now->pool; return s; }  // tasks of a task stay with its scheduler
Scope *rt_scope_pool(Pool *p) { Scope *s = rt_scope_threads(); s->pool = p; s->owner = 1; return s; }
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
    while (t && t->running) park(t);
    Exit *e = s->last; if (!e) break;
    s->last = e->next;
    Arena *old = rt_arena_set(0); e->run(&e->f); rt_fn_drop(&e->f); rt_arena_set(old); free(e);
  }
  if (t && t->owner) { t->pool->closed = 1; host_wake(); }
  free(t);
}
void rt_spawn(Scope *s, void (*run)(Fn *), Fn *f) {
  Task *t = calloc(1, sizeof *t); if (!t) die_oom();
  Arena *old = rt_arena_set(0); rt_fn_copy(&t->f, f); rt_arena_set(old);
  t->run = run; t->in = s; s->running++;
  if (s->pool) { static int64_t ids; t->pool = s->pool; t->id = ++ids; pool_ready(t); return; }
  if (!host_turns()) { *behind = t; behind = &t->next; return; }
  t->stack = stack_take();
  AWAY(host_start(ADDR(t)));
}
EXPORT(task) void task(int32_t at) {
  Task *t = (Task *)(uintptr_t)(uint32_t)at;
  stack_set(t->stack + STACK - 16); current = 0; now = t;
  char *stack = t->stack; run(t);
  *(char **)stack = stacks; stacks = stack;
}
