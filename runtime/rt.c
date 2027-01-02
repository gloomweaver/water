// SPDX-License-Identifier: MIT-0

// Runtime for compiled Water programs. Linked into every binary.
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#ifdef __APPLE__
#include <malloc/malloc.h>
#define SIZE_OF malloc_size
#else
#include <malloc.h>
#include <sched.h>
#include <sys/syscall.h>
#define SIZE_OF malloc_usable_size
#endif
#include <math.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <pthread.h>
#include <setjmp.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#ifndef __APPLE__
#include <stdio_ext.h>
#endif
#include <sys/uio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#ifdef __APPLE__
#include <sys/event.h>
#else
#include <sys/epoll.h>
#include <sys/eventfd.h>
#endif
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach-o/dyld.h>
#include <sys/random.h>
#endif

#define NOINLINE __attribute__((noinline))
// A name for assembly. The runtime behind `eval` gives all of them another beginning.
#define NAME_(x) #x
#define NAME(x) NAME_(x)

// Heap memory has one owner, which frees it. `own` is the block to free, or 0 for text that lives in the
// program, in an arena or inside another string. A list's `cap` is twice its capacity, plus 1 when it owns its
// heap block.
typedef struct { char *p; int64_t n; char *own; } Str;
typedef struct { char *p; int64_t n, cap; } List;

// ---- memory: a bump arena, or malloc when no arena is selected

typedef struct Chunk { struct Chunk *next; size_t used, size; } Chunk;
// A file that is part of the memory until its arena ends
typedef struct Mapping { struct Mapping *next, *all; char *p; size_t n; char *name; } Mapping;
typedef struct Arena { Chunk *head; pthread_mutex_t lock; Mapping *maps; struct Arena *outer; int64_t blocks, bytes, held; struct Catch *in; } Arena;

// ---- what each thread has of its own

// A task may go on in another thread after it waited. The first part of this goes with it, and the rest belongs to the thread.
typedef struct Here {
  Arena *current_; jmp_buf *catcher_; struct Callback *callbacks_; struct Frame *frames_; int last_errno_; const char *last_msg_;
  // For `catch`: the innermost one, where a crash goes, the heap of this task, the open scopes and arenas, and what the functions below need
  struct Catch *catch_; struct Base *base_; struct Nest *nest_; struct Exits *scopes_; Arena *arenas_; struct Move *move_; int abroad_, ended_, loose_;
  struct Hold *held_;  // the lock that this task has, see `rt_lock_enter`
  struct Chan *promised_; struct Scope *turn_;  // the results whose tasks are about to start, see `rt_task_new`; and the scope with `at_once` in which this task has a place
  int quiet_, last_;  // in a cleanup, which may wait even while all else ends; and in `main`, which ends after the others
  int assuming_;  // in a condition of `assume`, in tests
  const char *place_;  // of the `scope.spawn` that comes next, in tests
  struct Runner *runner_; struct Home *home_; struct Page *pages_; int page_count_; Chunk *spare_; char *sb_, *io_; size_t sn_, sc_; int chan_state_, table_, from_port_; char from_host_[128]; struct stat stat__;
  const char *took_from_; int64_t took_left_, took_room_; int took_ok_, took_depth_; char failure_[4096];
} Here;
__attribute__((used, visibility("hidden"))) __thread Here rt_here;
// These functions are compiled into the program, where the compiler would remember the address of a thread's variables while a task
// goes from one thread to another. So it does not see how the address comes about.
#if defined(__linux__) && defined(__aarch64__)
static inline __attribute__((always_inline)) Here *here(void) {
  Here *p; __asm__ volatile("mrs %0, tpidr_el0\n\tadd %0, %0, :tprel_hi12:" NAME(rt_here) "\n\tadd %0, %0, :tprel_lo12_nc:" NAME(rt_here) : "=r"(p)); return p;
}
#elif defined(__linux__) && defined(__x86_64__)
static inline __attribute__((always_inline)) Here *here(void) {
  Here *p; __asm__ volatile("movq %%fs:0, %0\n\tleaq " NAME(rt_here) "@tpoff(%0), %0" : "=r"(p)); return p;
}
#else
static NOINLINE Here *here(void) { Here *p = &rt_here; __asm__ volatile("" : "+r"(p) : : "memory"); return p; }
#endif
#define current (here()->current_)
#define spare (here()->spare_)
#define catcher (here()->catcher_)
#define why_failed (here()->failure_)
#define callbacks (here()->callbacks_)
#define frames (here()->frames_)
#define last_errno (here()->last_errno_)
#define last_msg (here()->last_msg_)
#define sb (here()->sb_)
#define io (here()->io_)
#define sn (here()->sn_)
#define sc (here()->sc_)
#define chan_state (here()->chan_state_)
#define from_host (here()->from_host_)
#define from_port (here()->from_port_)
static NOINLINE int *errno_here(void) { int *p = &errno; __asm__ volatile("" : "+r"(p) : : "memory"); return p; }
#undef errno
#define errno (*errno_here())

// `spare` is one block of an arena that ended, so that an arena in a loop or a busy function does not ask the system each time.
#if defined(__SANITIZE_ADDRESS__)
enum { MAX_SPARE = 0 };  // reused memory would hide mistakes from the checker
#else
enum { MAX_SPARE = 1 << 18 };
#endif

#ifdef WORKER
// A run of code for `eval` may use only so much memory.
static int64_t memory_left = INT64_MAX; static void out_of_room(void);
static void *counted(void *p) { if (p && (memory_left -= SIZE_OF(p)) < 0) out_of_room(); return p; }
static void *counted_malloc(size_t n) { if ((int64_t)n < 0 || (int64_t)n > memory_left) out_of_room(); return counted(malloc(n)); }
static void *counted_calloc(size_t k, size_t n) { return counted(calloc(k, n)); }
static void counted_free(void *p) { if (p) memory_left += SIZE_OF(p); free(p); }
static void *counted_realloc(void *p, size_t n) {
  if ((int64_t)n < 0 || (int64_t)n > memory_left) out_of_room();
  if (p) memory_left += SIZE_OF(p);
  return counted(realloc(p, n));
}
#define malloc counted_malloc
#define calloc counted_calloc
#define realloc counted_realloc
#define free counted_free
#endif

void (*rt_no_room)(void);  // for `box.c`
static void die_oom(void) { if (rt_no_room) rt_no_room(); fputs("out of memory\n", stderr); exit(1); }

// ---- the heaps

// Blocks of up to 1 KiB come from pages of our own, see "How memory works" in docs/details.md. Larger ones come from `malloc`.
// `eval` counts what `malloc` gives, and the address checker knows only blocks from there, so both do without these pages.
#if !defined(WORKER) && !defined(__SANITIZE_ADDRESS__)
#define OWN_HEAP
#endif
// What the processor hands from one core to another at once
#ifdef __APPLE__
enum { LINE = 128 };
#else
enum { LINE = 64 };
#endif

// The heap of a `catch`

// Everything that is allocated inside a `catch` belongs to it, and its end drops all of that at once. Small blocks are cut from pages, and each
// task has some of its own, a `Nest`. Large blocks come from the heap outside, and a table knows them. It also has the blocks that came in through a
// channel, and how many handles of each channel are inside.
typedef struct { uintptr_t what; int64_t n; } Entry;  // the address of a block, or that of a channel plus 1
//
// A scope whose tasks can be ended has one too, with `group`: these tasks are inside. It takes no crash.
typedef struct Catch {
  struct Catch *outer, *kids, *next; int group; int shield;  // a cleanup that runs after a crash has one with a shield: what happens around it does not reach it
  pthread_mutex_t lock, table_lock; _Atomic int crashed, shared;  // `shared` once there are tasks inside
  struct Held *waits; struct Nest *nests, *idle; Entry *all, few[32]; int64_t used, room; char *msg, *at; int64_t len;
  int64_t max; _Atomic int64_t spent; int counts; const char *where;  // the limit of `catch.limit`, or -1, and what is in use if this one or one around it has a limit
} Catch;
enum { PAGE_BITS = 14, PAGE_ = 1 << PAGE_BITS, KINDS_ = 66, KEEP = 32, KEEP_ALL = 1024, KEEP_LONG = 64 };  // pages that a thread, the program, and the program after a while keep ready
#ifdef WORKER
enum { SMALL = -1 };  // `eval` counts what `malloc` gives
#else
enum { SMALL = 1024 };
#endif
typedef struct Page { struct Page *next; struct Nest *of; } Page;  // 16 KiB, at a multiple of that
// `far` has blocks that other tasks gave back, and `freed` those that can be used again, by size.
typedef struct Nest { struct Nest *next, *idle; Page *first, *last; char *at, *end; _Atomic(void *) far; void *freed[KINDS_]; } Nest;
// While this is set, the functions that free the parts of a value move them out of the catch, or note them as something that came in.
typedef struct Move { int in; Catch *to; Nest *nest; } Move;

static _Atomic int caught_once;  // no block needs a second look before
int64_t rt_clock_mono(void);
// Another thread may see one of these two before the other, or neither. No address of a program is in the range then, because `region` begins as a place that none has.
static _Atomic uintptr_t region = (uintptr_t)1 << 63, region_size;
static _Atomic uintptr_t region_used; static pthread_once_t region_once = PTHREAD_ONCE_INIT;
static Page *pages; static int page_count, page_least; static int64_t page_ticks, cooled_at, system_page;
static uint32_t *cold_pages; static int cold_page_count;  // the numbers of pages that the system has back. A note in such a page would take its memory again.
static pthread_mutex_t page_lock = PTHREAD_MUTEX_INITIALIZER;
#if defined(__SANITIZE_ADDRESS__)
void __asan_poison_memory_region(void const volatile *, size_t); void __asan_unpoison_memory_region(void const volatile *, size_t);
#define HIDE(p, n) __asan_poison_memory_region(p, n)
#define SHOW(p, n) __asan_unpoison_memory_region(p, n)
#else
#define HIDE(p, n) ((void)(p))
#define SHOW(p, n) ((void)(p))
#endif
static inline uintptr_t region_at(void *p) { return (uintptr_t)p - atomic_load_explicit(&region, memory_order_relaxed); }
static inline int in_region(void *p) { return region_at(p) < atomic_load_explicit(&region_size, memory_order_relaxed); }
#ifdef OWN_HEAP
// A page with blocks of one size, outside of every `catch`. This is not in the page itself, so that nothing touches a page that the system has back.
typedef struct Slab { _Alignas(LINE) struct Slab *next, *prev; void *freed; char *at, *end; uint32_t size, used; uint8_t kind, full; } Slab;
// What other threads read of a page when they free a block. It is apart from the rest, which its owner writes all the time. `size` is 0 for a page of a `catch`.
typedef struct Mark { struct Home *of; uint32_t size; } Mark;
static Slab *slabs; static Mark *marks;
static inline Mark *mark_of(void *p) { return marks + (region_at(p) >> PAGE_BITS); }
static inline Slab *slab_of(void *p) { return slabs + (region_at(p) >> PAGE_BITS); }
static inline int in_page(void *p) { return in_region(p) && !mark_of(p)->size; }
#else
static inline int in_page(void *p) { return in_region(p); }
#endif
static void region_new(void) {
  for (size_t n = (size_t)1 << 37; n >= (size_t)1 << 28; n /= 4) {
    void *m = mmap(0, n + PAGE_, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_NORESERVE, -1, 0);
    if (m != MAP_FAILED) {
      region = ((uintptr_t)m + PAGE_ - 1) & ~(uintptr_t)(PAGE_ - 1); region_size = n;
      cold_pages = (uint32_t *)region; uintptr_t used = (n / PAGE_ * sizeof *cold_pages + PAGE_ - 1) & ~(uintptr_t)(PAGE_ - 1);
#ifdef OWN_HEAP
      slabs = (Slab *)(region + used); used += n / PAGE_ * sizeof *slabs; marks = (Mark *)(region + used); used += n / PAGE_ * sizeof *marks;
#endif
      region_used = used; system_page = sysconf(_SC_PAGESIZE); return;
    }
  }
}
// 0 if there is no room for more
static NOINLINE Page *page_new(void) {
  Here *h = here(); Page *p = h->pages_; if (p) { h->pages_ = p->next; h->page_count_--; return p; }
  int cold = 0; pthread_once(&region_once, region_new); pthread_mutex_lock(&page_lock);
  if ((p = pages)) { pages = p->next; if (--page_count < page_least) page_least = page_count; }
  else if (cold_page_count) { p = (Page *)(region + (uintptr_t)cold_pages[--cold_page_count] * PAGE_); cold = 1; }
  pthread_mutex_unlock(&page_lock);
#ifdef __APPLE__
  if (cold && system_page <= PAGE_) madvise(p, PAGE_, MADV_FREE_REUSE);  // so that the system counts it again
#endif
  (void)cold;
  if (p) return p;
  if (region_used >= region_size) return 0;
  uintptr_t at = atomic_fetch_add(&region_used, PAGE_); return at < region_size ? (Page *)(region + at) : 0;
}
// Gives the memory of a page back to the system. Its addresses stay.
static void page_cold(Page *p) {
  if (system_page <= PAGE_) {
#ifdef __APPLE__
    if (madvise(p, PAGE_, MADV_FREE_REUSABLE)) madvise(p, PAGE_, MADV_FREE);  // the first one also lowers the memory that the system shows
#else
    madvise(p, PAGE_, MADV_DONTNEED);
#endif
  }
  pthread_mutex_lock(&page_lock); cold_pages[cold_page_count++] = ((uintptr_t)p - region) / PAGE_; pthread_mutex_unlock(&page_lock);
}
// After a peak, a part of the pages that nobody has needed for a while goes back to the system.
static void pages_cool(void) {
  pthread_mutex_lock(&page_lock);
  int n = page_least < page_count - KEEP_LONG ? page_least : page_count - KEEP_LONG; Page *p = 0;
  n = n > 0 ? n / 4 + 1 : 0;
  for (int i = 0; i < n; i++) { Page *k = pages; pages = k->next; k->next = p; p = k; }
  page_count -= n; page_least = page_count; cooled_at = rt_clock_mono();
  pthread_mutex_unlock(&page_lock);
  while (p) { Page *n = p->next; page_cold(p); p = n; }
}
static void page_free(Page *p) {
  pthread_mutex_lock(&page_lock); int keep = page_count < KEEP_ALL;
  if (keep) { p->next = pages; pages = p; page_count++; }
  // The watcher calls `pages_cool` where there are tasks. This is for programs without any.
  int cool = ++page_ticks % 64 == 0 && rt_clock_mono() - cooled_at > 200000000;
  pthread_mutex_unlock(&page_lock);
  if (!keep) page_cold(p);
  if (cool) pages_cool();
}
static void pages_leave(void) { Here *h = here(); while (h->pages_) { Page *p = h->pages_; h->pages_ = p->next; page_free(p); } h->page_count_ = 0; }

// The heap outside of every `catch`. Each thread has pages of its own, with blocks of one size each.
#ifdef OWN_HEAP
enum { SIZES = SMALL / 16 + 1 };
// `now` has the pages with room, by size. A thread takes from the first one. `far` has blocks that other threads gave back.
typedef struct Home { Slab *now[SIZES]; struct Home *idle; _Alignas(LINE) _Atomic(void *) far; } Home;
static Slab no_slab; static Home *idle_homes;
static void home_leave(void *p);
#ifdef __APPLE__
void _tlv_atexit(void (*f)(void *), void *p);  // what `thread_local` of C++ uses. The destructor of a key comes after `rt_here` is gone, and the pages in it would be lost.
static void at_thread_end(Home *m) { _tlv_atexit(home_leave, m); }
#else
static pthread_key_t home_key; static pthread_once_t home_once = PTHREAD_ONCE_INIT;
static void home_key_new(void) { if (pthread_key_create(&home_key, home_leave)) die_oom(); }
static void at_thread_end(Home *m) { pthread_once(&home_once, home_key_new); pthread_setspecific(home_key, m); }
#endif
static NOINLINE Home *home_new(Here *h) {
  pthread_mutex_lock(&page_lock); Home *m = idle_homes; if (m) idle_homes = m->idle; pthread_mutex_unlock(&page_lock);
  if (!m) { if (posix_memalign((void **)&m, LINE, sizeof *m)) die_oom(); memset(m, 0, sizeof *m); for (int i = 0; i < SIZES; i++) m->now[i] = &no_slab; }
  at_thread_end(m); return h->home_ = m;
}
// Short texts are common, so there are blocks of 8 bytes. All others are a multiple of 16, and lie at one.
static inline int size_kind(size_t n) { return n <= 8 ? 0 : (n + 15) / 16; }
static inline void *slab_take(Slab *s) {
  void *p = s->freed; if (p) { s->freed = *(void **)p; s->used++; return p; }
  if (s->at < s->end) { p = s->at; s->at += s->size; s->used++; return p; }
  return 0;
}
static void slab_out(Home *m, Slab *s) {
  if (s->prev) s->prev->next = s->next; else m->now[s->kind] = s->next ? s->next : &no_slab;
  if (s->next) s->next->prev = s->prev;
}
static void slab_end(Slab *s) {
  marks[s - slabs].size = 0; Page *p = (Page *)(region + (uintptr_t)(s - slabs) * PAGE_); Here *h = here();
  if (h->page_count_ < KEEP) { p->next = h->pages_; h->pages_ = p; h->page_count_++; } else page_free(p);
}
// It was full, or nothing in it is in use any more.
static NOINLINE void slab_change(Home *m, Slab *s) {
  Slab *first = m->now[s->kind];
  if (s->full) {
    s->full = 0; s->prev = s->next = 0;
    if (first == &no_slab) m->now[s->kind] = first = s;
    else { s->prev = first; if ((s->next = first->next)) s->next->prev = s; first->next = s; }
  }
  if (!s->used && s != first) { slab_out(m, s); slab_end(s); }
}
static inline void slab_give(Home *m, Slab *s, void *p) {
  *(void **)p = s->freed; s->freed = p;
  if (__builtin_expect(--s->used == 0 || s->full, 0)) slab_change(m, s);
}
static void far_home(Home *m) { for (void *f = atomic_exchange(&m->far, 0); f;) { void *n = *(void **)f; slab_give(m, slab_of(f), f); f = n; } }
// From the first page of this size that has room
static void *kind_take(Home *m, int kind) {
  for (Slab *s; (s = m->now[kind]) != &no_slab; slab_out(m, s), s->full = 1) { void *p = slab_take(s); if (p) return p; }
  return 0;
}
static NOINLINE void *home_slow(Home *m, int kind) {
  if (m->far) far_home(m);
  void *p = kind_take(m, kind); if (p) return p;
  // A block that is up to a quarter larger, before a new page. Otherwise a program whose usual sizes change would keep many pages with a few blocks in each.
  for (int k = kind + 1; k <= kind + (kind + 1) / 4 + 1 && k < SIZES; k++) if ((p = kind_take(m, k))) return p;
  char *b = (char *)page_new(); if (!b) return 0;
  Slab *s = slab_of(b); uint32_t size = kind ? kind * 16 : 8;
  *mark_of(b) = (Mark){m, size}; *s = (Slab){.at = b, .end = b + PAGE_ / size * size, .size = size, .kind = kind}; m->now[kind] = s; return slab_take(s);
}
// At the end of a thread, also of one that C started. The next new thread takes over the pages that are still in use.
static void home_leave(void *p) {
  Here *h = here(); Home *m = p; if (h->home_ == m) h->home_ = 0;
  far_home(m);
  for (int i = 0; i < SIZES; i++) { Slab *s = m->now[i]; if (s != &no_slab && !s->used) { slab_out(m, s); slab_end(s); } }
  pages_leave(); pthread_mutex_lock(&page_lock); m->idle = idle_homes; idle_homes = m; pthread_mutex_unlock(&page_lock);
}
static inline void *heap_new(size_t n) {
  if (n > SMALL) return malloc(n);
  Here *h = here(); Home *m = h->home_; if (__builtin_expect(!m, 0)) m = home_new(h);
  int kind = size_kind(n); void *p = slab_take(m->now[kind]);
  if (__builtin_expect(!p, 0) && !(p = home_slow(m, kind))) p = malloc(n);
  return p;
}
static inline void heap_free(void *p) {
  if (!in_region(p)) { free(p); return; }
  Home *m = mark_of(p)->of; if (m == here()->home_) { slab_give(m, slab_of(p), p); return; }
  void *f = m->far; do *(void **)p = f; while (!atomic_compare_exchange_weak(&m->far, &f, p));
}
static NOINLINE void *heap_grow(void *p, size_t n) {
  if (!p) return heap_new(n);
  if (!in_region(p)) return realloc(p, n);
  size_t k = mark_of(p)->size; if (n <= k) return p;
  void *q = heap_new(n); if (q) { memcpy(q, p, k); heap_free(p); } return q;
}
#else
static inline void *heap_new(size_t n) { return malloc(n); }
static inline void heap_free(void *p) { free(p); }
static inline void *heap_grow(void *p, size_t n) { return realloc(p, n); }
#endif

// Memory for `catch.limit`: whole pages, larger blocks and the parts of arenas. So small blocks cost nothing extra.
static NOINLINE void spend(Catch *c, int64_t n) { for (; c && c->counts; c = c->outer) c->spent += n; }
void rt_fail(const char *pos, const char *msg, int64_t n);
static NOINLINE _Noreturn void over_limit(Catch *c) {
  int64_t n = c->max; const char *unit = "bytes"; if (n && !(n & 0xfffff)) { n >>= 20; unit = "MB"; } else if (n && !(n & 1023)) { n >>= 10; unit = "KB"; }
  char b[96]; int k = snprintf(b, sizeof b, "out of memory: this `catch` may use %lld %s", (long long)n, unit);
  rt_fail(c->where, b, k); __builtin_unreachable();
}
// The catch that `n` more bytes are too much for
static Catch *full(Catch *c, int64_t n) {
  for (; c && c->counts; c = c->outer) if (c->max >= 0 && (n > c->max || c->spent > c->max - n)) return c;
  return 0;
}
// Crashes if `n` more bytes are too much. Where a crash would leave something half done, `loose_` or a move puts that off until the next time.
static void room_for(Here *h, Catch *in, int64_t n) {
  if (!in || !in->counts || h->loose_ || h->move_ || h->abroad_) return;
  Catch *c = full(in, n); if (c) over_limit(c);
}
// The same for a function that has a file open, which it closes first
static Catch *no_room(int64_t n) { Here *h = here(); return full(h->current_ ? h->current_->in : h->catch_, n); }
static NOINLINE Nest *nest_new(Here *h) {
  Catch *c = h->catch_; int all = c->shared; if (c->counts && !c->idle) room_for(h, c, PAGE_);
  if (all) pthread_mutex_lock(&c->table_lock);
  Nest *k = c->idle;
  if (k) c->idle = k->idle;
  else {
    Page *p = page_new();
    if (p) {
      spend(c, PAGE_); k = (Nest *)(p + 1); SHOW(k, sizeof *k); memset(k, 0, sizeof *k); p->of = k; p->next = 0; k->first = k->last = p;
      k->at = (char *)(((uintptr_t)(k + 1) + 15) & ~(uintptr_t)15); k->end = (char *)p + PAGE_; k->next = c->nests; c->nests = k;
    }
  }
  if (all) pthread_mutex_unlock(&c->table_lock);
  return h->nest_ = k;
}
static void nests_end(Catch *c) {
  Here *h = here();
  for (Nest *k = c->nests; k;) {
    Page *p = k->first; k = k->next;
    while (p) { Page *n = p->next; HIDE(p + 1, PAGE_ - sizeof *p); if (h->page_count_ < KEEP) { p->next = h->pages_; h->pages_ = p; h->page_count_++; } else page_free(p); p = n; }
  }
}
// A block begins at a multiple of 16. The 8 bytes before it say how many times 16 bytes it takes, with them.
static inline void *cut(Nest *k, size_t kind) {
  if (k->at + kind * 16 + 8 > k->end) return 0;
  int64_t *b = (int64_t *)(k->at + 8); k->at += kind * 16; SHOW(b, kind * 16); *b = kind; return b + 1;
}
static inline void *reuse(Nest *k, size_t kind) { void *f = k->freed[kind]; if (f) { SHOW(f, kind * 16 - 8); k->freed[kind] = *(void **)f; } return f; }
static NOINLINE void *small_slow(Nest *k, size_t kind) {
  for (void *f = atomic_exchange(&k->far, 0); f;) {
    void *n = *(void **)f; size_t q = ((int64_t *)f)[-1]; *(void **)f = k->freed[q]; k->freed[q] = f; HIDE((char *)f + 8, q * 16 - 16); f = n;
  }
  void *f = reuse(k, kind); if (f || (f = cut(k, kind))) return f;
  Here *h = here(); room_for(h, h->catch_, PAGE_);
  Page *p = page_new(); if (!p) return 0;
  spend(h->catch_, PAGE_); p->of = k; p->next = 0; k->last->next = p; k->last = p; k->at = (char *)(p + 1); k->end = (char *)p + PAGE_; return cut(k, kind);
}
static inline void *small_new(Here *h, size_t n) {
  Nest *k = h->nest_; if (!k && !(k = nest_new(h))) return 0;
  size_t kind = (n + 23) / 16; void *f = reuse(k, kind);
  if (f || (!k->far && (f = cut(k, kind)))) return f;
  return small_slow(k, kind);
}
static inline void small_free(Here *h, void *p) {
  Nest *k = ((Page *)((uintptr_t)p & ~(uintptr_t)(PAGE_ - 1)))->of; int64_t kind = ((int64_t *)p)[-1];
  if (k == h->nest_) { *(void **)p = k->freed[kind]; k->freed[kind] = p; HIDE((char *)p + 8, kind * 16 - 16); return; }
  void *f = k->far; do *(void **)p = f; while (!atomic_compare_exchange_weak(&k->far, &f, p));
}
static inline size_t size_of(void *p) {
  if (!in_region(p)) return SIZE_OF(p);
#ifdef OWN_HEAP
  size_t n = mark_of(p)->size; if (n) return n;
#endif
  return ((int64_t *)p)[-1] * 16 - 8;
}

static inline uint64_t entry_place(uintptr_t what) { return ((uint64_t)what >> 3) * 0x9E3779B97F4A7C15u >> 20; }
static void table_put(Catch *c, uintptr_t what, int64_t n) {
  if (!c->all) { memset(c->few, 0, sizeof c->few); c->all = c->few; c->room = 32; }
  if (c->used * 2 >= c->room) {
    Entry *old = c->all; int64_t k = c->room; c->all = calloc(k * 2, sizeof *old); if (!c->all) die_oom();
    c->room = k * 2; c->used = 0; for (int64_t i = 0; i < k; i++) if (old[i].what) table_put(c, old[i].what, old[i].n);
    if (old != c->few) free(old);
  }
  uint64_t m = c->room - 1, i = entry_place(what) & m; while (c->all[i].what && c->all[i].what != what) i = (i + 1) & m;
  if (!c->all[i].what) { c->all[i] = (Entry){what, 0}; c->used++; }
  c->all[i].n += n;
}
static int table_take(Catch *c, uintptr_t what) {
  if (!c->used) return 0;
  Entry *all = c->all; uint64_t m = c->room - 1, i = entry_place(what) & m;
  while (all[i].what != what) { if (!all[i].what) return 0; i = (i + 1) & m; }
  if (--all[i].n) return 1;
  for (uint64_t j = i;;) {  // what follows moves up, so that a search never meets a gap
    j = (j + 1) & m; if (!all[j].what) break;
    if (((j - entry_place(all[j].what)) & m) >= ((j - i) & m)) { all[i] = all[j]; i = j; }
  }
  all[i].what = 0; c->used--; return 1;
}
static void known(Catch *c, uintptr_t what) { if (c->counts && !(what & 1)) spend(c, size_of((void *)what)); int all = c->shared; if (all) pthread_mutex_lock(&c->table_lock); table_put(c, what, 1); if (all) pthread_mutex_unlock(&c->table_lock); }
static void forgotten(Catch *c, uintptr_t what) {
  for (int hit = 0; c && !hit; c = c->outer) { int all = c->shared; if (all) pthread_mutex_lock(&c->table_lock); hit = table_take(c, what); if (all) pthread_mutex_unlock(&c->table_lock); if (hit && c->counts && !(what & 1)) spend(c, -(int64_t)size_of((void *)what)); }
}

static NOINLINE void *caught_new(Here *h, size_t n) {
  void *p = (int64_t)n <= SMALL && !h->abroad_ ? small_new(h, n) : 0;
  if (!p) room_for(h, h->catch_, n);
  if (!p && (p = heap_new(n))) known(h->catch_, (uintptr_t)p);
  return p;
}
static NOINLINE void caught_free(Here *h, void *p) { if (in_page(p)) { small_free(h, p); return; } forgotten(h->catch_, (uintptr_t)p); heap_free(p); }
static NOINLINE void *caught_grow(Here *h, void *p, size_t n) {
  if (!p) return caught_new(h, n);
  if (in_page(p)) { size_t k = size_of(p); void *q = caught_new(h, n); if (q) { memcpy(q, p, k < n ? k : n); small_free(h, p); } return q; }
  if (h->catch_->counts) { int64_t more = n - size_of(p); if (more > 0) room_for(h, h->catch_, more); }
  forgotten(h->catch_, (uintptr_t)p); p = heap_grow(p, n); if (p) known(h->catch_, (uintptr_t)p);
  return p;
}
// For the memory of Water values, in place of `malloc`, `free` and `realloc`
static inline int catching(Here **h) { return __builtin_expect(atomic_load_explicit(&caught_once, memory_order_relaxed), 0) && (*h = here())->catch_; }
static inline void *mem_new(size_t n) { Here *h; return catching(&h) ? caught_new(h, n) : heap_new(n); }
static inline void mem_free(void *p) { Here *h; if (p && catching(&h)) caught_free(h, p); else if (p) heap_free(p); }
static inline void *mem_grow(void *p, size_t n) { Here *h; return catching(&h) ? caught_grow(h, p, n) : heap_grow(p, n); }

// Goes to another catch, or to none, for memory that belongs there.
typedef struct { Catch *c; Nest *nest; int abroad; } Side;
static NOINLINE Side side_to(Catch *c) {
  Here *h = here(); Side old = {h->catch_, h->nest_, h->abroad_};
  if (c != old.c) { h->catch_ = c; h->nest_ = 0; h->abroad_ = 1; }
  return old;
}
static NOINLINE void side_back(Side s) { Here *h = here(); h->catch_ = s.c; h->nest_ = s.nest; h->abroad_ = s.abroad; }

static inline int moving(void) { Here *h; return catching(&h) && h->move_; }
// A block of a value that moves. The result is where it is from now on. Large blocks stay where they are.
static NOINLINE void *moved(void *p) {
  Here *h = here(); Move *m = h->move_; Catch *c = h->catch_;
  if (m->in) { known(c, (uintptr_t)p); return p; }
  if (!in_page(p)) { forgotten(c, (uintptr_t)p); if (m->to) known(m->to, (uintptr_t)p); return p; }
  size_t n = size_of(p); void *q; Nest *mine = h->nest_;
  if (m->to) { h->catch_ = m->to; h->nest_ = m->nest; q = caught_new(h, n); m->nest = h->nest_; h->catch_ = c; h->nest_ = mine; }
  else q = heap_new(n);
  if (!q) die_oom();
  memcpy(q, p, n); small_free(h, p); return q;
}
static void move_value(void (*drop)(void *), void *v, Move *m) { here()->move_ = m; drop(v); here()->move_ = 0; }

void *rt_alloc(int64_t n) {
  if (n <= 0) n = 1;
  Here *h = here(); Arena *a = h->current_;
  if (!a) { void *p = __builtin_expect(atomic_load_explicit(&caught_once, memory_order_relaxed), 0) && h->catch_ ? caught_new(h, n) : heap_new(n); if (!p) die_oom(); return p; }
  n = (n + 15) & ~15;
  pthread_mutex_lock(&a->lock);
  Chunk *c = a->head;
  if (!c || c->used + n > c->size) {
    size_t size = c ? c->size * 2 : 4096;
    if (size > 1 << 24) size = 1 << 24;
    if (size < (size_t)n) size = n;
    if (a->in && a->in->counts) { pthread_mutex_unlock(&a->lock); room_for(h, a->in, size); pthread_mutex_lock(&a->lock); }
    Chunk *k = h->spare_;
    if (k && k->size >= size) { h->spare_ = 0; size = k->size; }
    else if (!(k = malloc(sizeof(Chunk) + 16 + size))) die_oom();
    k->next = c; k->used = 0; k->size = size; a->held += size; if (a->in) spend(a->in, size);
    a->head = c = k;
  }
  char *p = (char *)(((uintptr_t)(c + 1) + 15) & ~(uintptr_t)15) + c->used;
  c->used += n; a->blocks++; a->bytes += n;
  pthread_mutex_unlock(&a->lock);
  return p;
}
Arena *rt_arena_new(void) {
  Arena *a = calloc(1, sizeof *a);
  if (!a) die_oom();
  pthread_mutex_init(&a->lock, 0); a->outer = here()->arenas_; here()->arenas_ = a; a->in = here()->catch_;
  return a;
}
static void unmap(Mapping *m);
void rt_arena_free(Arena *a) {
  Arena **at = &here()->arenas_; while (*at && *at != a) at = &(*at)->outer;
  if (*at) *at = a->outer;
  if (a->in) spend(a->in, -a->held);
  if (a->maps) unmap(a->maps);
  for (Chunk *c = a->head; c;) {
    Chunk *n = c->next;
    if (c->size <= MAX_SPARE && (!spare || spare->size < c->size)) { free(spare); spare = c; } else free(c);
    c = n;
  }
  free(a);
}
int64_t rt_arena_blocks(Arena *a) { return a->blocks; }
int64_t rt_arena_bytes(Arena *a) { return a->bytes; }
int rt_arenas(void) { return here()->arenas_ != 0; }  // whether this task has an arena open
Arena *rt_arena_set(Arena *a) { Arena *old = current; current = a; return old; }

// ---- failure

// Water functions that C may call until the current calls of C functions return, innermost first
typedef struct Callback { struct Callback *next; int64_t site; void *f; } Callback;

static void ct_fail(const char *pos, const char *msg, int64_t n);
static int ct_fd;  // set while the compiler runs this program at compile time

// Where a crash goes. `at` is the place in a catch, or in the function that starts a task.
typedef struct Base { jmp_buf at; Callback *calls; struct Exits *scopes; Arena *arenas, *arena; struct Frame *dirs; struct Hold *held; int quiet; } Base;
// Whether what runs here can be left. C code that called back into Water cannot be left halfway.
static int leavable(Here *h) { return h->base_ && h->callbacks_ == h->base_->calls; }
static Catch *catch_of(Here *h) { Catch *c = h->catch_; while (c && c->group) c = c->outer; return c; }
static int catchable(Here *h) { return leavable(h) && catch_of(h); }
// When the system asks the program to stop: 1 when all tasks have to end, and 2 when `main` has to, too. `stoppable` is set in programs that have
// something to do then.
static _Atomic int stoppable, stopping; static int stop_fds[2][2] = {{-1, -1}, {-1, -1}};
static int must_end(Here *h); static _Noreturn void raise_crash(void);
// Set for good once anything has ended early. Channels and connections look at it first, because a task that never has to wait there ends as well.
static _Atomic int some_end;
static NOINLINE void end_now(void) { if (must_end(here())) raise_crash(); }
static inline void may_end_now(void) { if (__builtin_expect(atomic_load_explicit(&some_end, memory_order_relaxed), 0)) end_now(); }
// This can be read once `stopping` ends what waits here.
static int stop_fd(void) { Here *h = here(); return stoppable && !h->quiet_ && leavable(h) ? stop_fds[h->last_][0] : -1; }
// Whether tasks around this one can end it. Does not return if one has.
static int may_end(void) { Here *h = here(); if (must_end(h)) raise_crash(); return leavable(h) && h->catch_ && h->catch_->shared; }
static void block_begin(void); static void block_end(void);
static _Noreturn void crash(const char *pos, const char *msg, int64_t n);

// What a task has while the function that opened a lock runs. Such a function never waits. The one of `lock` or `write` takes its memory from outside of
// every `catch`, because the value of the lock stays there, and `side` is the way back.
typedef struct Hold { struct Chan *lock; int64_t changes; Str *at; Side side; Arena *arena; char *why; } Hold;
// Channels and scopes ask this first, because waiting with a lock could stop everybody else for good.
static NOINLINE _Noreturn void held_fail(const char *what);
static inline void may_wait(const char *what) { if (__builtin_expect(here()->held_ != 0, 0)) held_fail(what); }

static _Atomic int skipped;  // whether `assume` left out the input of the test that runs
void rt_fail(const char *pos, const char *msg, int64_t n) {
  Here *h = here(); Hold *k = h->held_; if (k && k->side.c && !catch_of(h)) side_back(k->side);  // the crash is for the catch around the lock
  if (catchable(here())) crash(pos, msg, n);
  if (ct_fd) ct_fail(pos, msg, n);
  if (catcher) { snprintf(why_failed, sizeof why_failed, "%s: %.*s", pos, (int)n, msg); h->held_ = 0; longjmp(*catcher, 1); }
  fflush(stdout);
  fprintf(stderr, "%s: panic: %.*s\n", pos, (int)n, msg);
  exit(101);
}
// `?` in a test ends the test, whatever is around it.
static void fail_whole(void) { Here *h = here(); h->catch_ = 0; h->base_ = 0; h->nest_ = 0; }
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
// For the backend without an instruction for these
#define OVER(name, type, how) int32_t rt_##name(int64_t a, int64_t b) { type r; return how((type)a, (type)b, &r); }
OVER(saddo, int64_t, __builtin_add_overflow) OVER(ssubo, int64_t, __builtin_sub_overflow) OVER(smulo, int64_t, __builtin_mul_overflow)
OVER(uaddo, uint64_t, __builtin_add_overflow) OVER(usubo, uint64_t, __builtin_sub_overflow) OVER(umulo, uint64_t, __builtin_mul_overflow)
void rt_div_zero(const char *pos) { rt_fail(pos, "division by zero", 16); }

// With `--profile`, whoever wants to know gets the size of each copy of a value. The other programs have no code for it.
#ifdef PROFILE
void (*rt_copies)(int64_t n);
#define COPIED(n) do { if (rt_copies) rt_copies(n); } while (0)
#else
#define COPIED(n) ((void)0)
#endif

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
void rt_str_copy(Str *o, Str *a) { COPIED(a->n); Str r = new_str(a->n); memcpy(r.p, a->p, a->n); *o = r; }
// These are for functions that have something open or locked: the limit of a `catch` is looked at later, when the next memory is taken.
static Str new_str_loose(int64_t n) { Here *h = here(); h->loose_++; Str r = new_str(n); h->loose_--; return r; }
void rt_str_out(Str *o, Str *a) { Here *h = here(); h->loose_++; rt_str_copy(o, a); h->loose_--; }
void rt_str_drop(Str *s) {
  if (!s->own) return;
  if (moving()) { char *q = moved(s->own); s->p = q + (s->p - s->own); s->own = q; return; }
  mem_free(s->own);
}
// `s` gets a copy of `b`, which may be a part of it. The memory that it has is used again if it fits.
void rt_str_set(Str *s, Str *b) {
  size_t n = b->n, have = s->own ? size_of(s->own) : 0;
  if (n && have >= n && have / 4 <= n + 64) { COPIED(b->n); memmove(s->own, b->p, n); s->p = s->own; s->n = n; return; }
  Str r; rt_str_copy(&r, b); rt_str_drop(s); *s = r;
}
// `s` becomes `b`, which is a part of it. The memory stays, unless most of it would be for nothing.
void rt_str_cut(Str *s, Str *b) {
  if (s->own && size_of(s->own) / 4 > (size_t)b->n + 64) { rt_str_set(s, b); return; }
  s->p = b->p; s->n = b->n;
}
// The `leave` functions move what is in an arena to the heap. They run with no arena selected.
void rt_str_leave(Str *s) { if (!s->own) rt_str_copy(s, s); }
void rt_str_append(Str *s, Str *b) {  // `b` may be part of `s`
  if (!b->n) return;
  if (s->own && s->p != s->own && size_of(s->own) >= (size_t)(s->p - s->own + s->n + b->n)) { memcpy(s->p + s->n, b->p, b->n); s->n += b->n; return; }
  if (!s->own || s->p != s->own) {
    // This goes to the heap even if an arena is selected. A text in an arena does not know how much room it has, so each addition would copy it.
    Arena *a = current; current = 0;
    Str r; rt_str_concat(&r, s, b); rt_str_drop(s); *s = r; current = a; return;
  }
  int inside = b->p >= s->p && b->p < s->p + s->n; int64_t at = inside ? b->p - s->p : 0, n = b->n;
  // A text that grows gets room for more, so that adding to it again and again stays quick.
  char *p = s->own; size_t need = s->n + n;
  if (size_of(p) < need) {
    size_t more = need / 2;
#ifdef WORKER
    if ((int64_t)(need + more) > memory_left) more = 0;
#endif
    p = mem_grow(p, need + more); if (!p) die_oom();
  }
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
static const char PAIRS[] =
  "0001020304050607080910111213141516171819202122232425262728293031323334353637383940414243444546474849"
  "5051525354555657585960616263646566676869707172737475767778798081828384858687888990919293949596979899";
// Writes a number so that it ends before `end`, two digits at a time. The result is where it starts.
static inline char *digits(char *end, uint64_t v) {
  for (; v > 99; v /= 100) { end -= 2; memcpy(end, PAIRS + v % 100 * 2, 2); }
  if (v > 9) { end -= 2; memcpy(end, PAIRS + v * 2, 2); } else *--end = '0' + v;
  return end;
}
// Adds texts and numbers at the end of `s`. They may be parts of `s`.
void rt_str_add(Str *s, Piece *a, int64_t k) {
  size_t need = s->n; char *old = 0, *p = s->own;
  for (int64_t i = 0; i < k; i++) need += a[i].n < 0 ? 20 : a[i].n;
  if (p && p != s->p && size_of(p) >= s->p - p + need) p = s->p;
  else if (!p || p != s->p || size_of(p) < need) {
    size_t more = need / 2;
#ifdef WORKER
    if ((int64_t)(need + more) > memory_left) more = 0;
#endif
    if (p && p == s->p && !within(s, a, k)) { p = mem_grow(p, need + more); if (!p) die_oom(); }
    else { old = p; p = mem_new(need + more + 1); if (!p) die_oom(); memcpy(p, s->p, s->n); }
  }
  char *w = p + s->n;
  for (int64_t i = 0; i < k; i++) {
    if (a[i].n >= 0) { w = put_piece(w, a[i].p, a[i].n); continue; }
    // There is room for 20 characters, so that many are copied, whatever the number has.
    char b[40]; int64_t v = a[i].i; char *d = digits(b + 20, v < 0 ? -(uint64_t)v : (uint64_t)v);
    if (v < 0) *--d = '-';
    memcpy(w, d, 20); w += b + 20 - d;
  }
  if (p != s->p) s->p = s->own = p;
  s->n = w - p; mem_free(old);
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
// This never sees where the list is, and most lists that end have nothing to free after a move. So that part goes into the code that calls `list_free`.
static NOINLINE char *gone(char *p) { if (moving()) return moved(p); mem_free(p); return p; }
static inline void list_free(List *l) { if (l->cap & 1) l->p = gone(l->p); }
void rt_list_drop(List *l) { list_free(l); }
// Empties a list whose items own nothing. It keeps its memory for the next items, but gives a large block back.
#if defined(__SANITIZE_ADDRESS__)
enum { KEEP_LIST = 0 };  // reused memory would hide mistakes from the checker
#else
enum { KEEP_LIST = 4096 };  // bytes
#endif
void rt_list_clear(List *l, int64_t size) {
  if (!(l->cap & 1) || (l->cap >> 1) * size <= KEEP_LIST) { l->n = 0; return; }
  list_free(l); *l = (List){0};
}
void rt_list_new(List *l, int64_t n, int64_t size) { l->n = n; if (n) list_set(l, rt_alloc(n * size), n); else { l->p = 0; l->cap = 0; } }
void rt_list_dup(List *o, List *l, int64_t size) { COPIED(l->n * size); List r; rt_list_new(&r, l->n, size); if (l->n) memcpy(r.p, l->p, l->n * size); *o = r; }
// Room for `n` items, and for more of them later
static __attribute__((noinline, cold)) void grow(List *l, int64_t n, int64_t size) {
  int64_t cap = l->cap >> 1;
  cap = cap < 4 ? 4 : cap * 2;
  if (cap < n) cap = n;
  if (!current && l->cap & 1) { char *p = mem_grow(l->p, cap * size); if (!p) die_oom(); list_set(l, p, cap); return; }
  char *p = rt_alloc(cap * size);
  if (l->n) memcpy(p, l->p, l->n * size);
  list_free(l); list_set(l, p, cap);
}
typedef struct { char *p; int64_t cap; } Room;
static __attribute__((noinline, cold)) Room more(char *p, int64_t n, int64_t cap, int64_t size) { List l = {p, n, cap}; grow(&l, n + 1, size); return (Room){l.p, l.cap}; }
// Small enough to become part of the loop that calls it. `more` never sees where the list is, so a loop can keep all of it in registers.
void rt_grow(List *l, int64_t size) { if (l->n >= l->cap >> 1) { Room r = more(l->p, l->n, l->cap, size); l->p = r.p; l->cap = r.cap; } }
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
  COPIED(cap * total);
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
  int64_t rt_vsum_##k(V##k *a) { int64_t r = 0; for (int i = 0; i < (int)(16 / sizeof(elem)); i++) r += (*a)[i]; return r; } \
  int32_t rt_vbits_##k(M##k *a) { int32_t r = 0; for (int i = 0; i < (int)(16 / sizeof(elem)); i++) r |= ((*a)[i] < 0) << i; return r; }
#define ROUND(k, elem, f, how) elem rt_##f##_##k(elem x) { return how(x); } \
  void rt_v##f##_##k(V##k *r, V##k *a) { for (int i = 0; i < (int)(16 / sizeof(elem)); i++) (*r)[i] = how((*a)[i]); }
#define FLOATS(k, elem, mask) LANES(k, elem, elem, mask) \
  void rt_vdiv_##k(V##k *r, V##k *a, V##k *b) { *r = *a / *b; } \
  void rt_vclt_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a < *b); } \
  void rt_vcle_##k(M##k *r, V##k *a, V##k *b) { *r = (M##k)(*a <= *b); }
INTS(b, uint8_t, uint32_t, int8_t) INTS(h, uint16_t, uint32_t, int16_t) INTS(w, uint32_t, uint32_t, int32_t) INTS(l, uint64_t, uint64_t, int64_t)
FLOATS(s, float, int32_t) FLOATS(d, double, int64_t)
ROUND(s, float, sqrt, __builtin_sqrtf) ROUND(s, float, floor, __builtin_floorf) ROUND(s, float, ceil, __builtin_ceilf)
ROUND(s, float, trunc, __builtin_truncf) ROUND(s, float, abs, __builtin_fabsf)
ROUND(d, double, sqrt, __builtin_sqrt) ROUND(d, double, floor, __builtin_floor) ROUND(d, double, ceil, __builtin_ceil)
ROUND(d, double, trunc, __builtin_trunc) ROUND(d, double, abs, __builtin_fabs)
// Looks up 16 bytes at once: those of `t` at the places in `i`, of which the lowest 4 bits count. Release builds put this right into the loop around
// it. The first x86-64 processors do not have the instruction. Asking what this one can do once at the start leaves one comparison here.
typedef uint8_t Bytes __attribute__((vector_size(16)));
#if defined(__aarch64__)
#include <arm_neon.h>
#elif defined(__x86_64__)
#include <cpuid.h>
int rt_has_pshufb, rt_has_avx2;
__attribute__((constructor)) static void look_at_processor(void) {
  unsigned a, b, c, d;
  rt_has_pshufb = __get_cpuid(1, &a, &b, &c, &d) && c >> 9 & 1;
  __builtin_cpu_init();
  rt_has_avx2 = __builtin_cpu_supports("avx2") != 0;  // also asks whether the system saves the wide registers
}
// Whether to take the version for 32 bytes of a function with `Simd.Max`
int rt_wide(void) { return rt_has_avx2; }
__attribute__((noinline, cold)) static Bytes table_slowly(Bytes t, Bytes i) { Bytes r; for (int k = 0; k < 16; k++) r[k] = t[i[k]]; return r; }
#endif
__attribute__((always_inline)) inline Bytes rt_table(Bytes t, Bytes i) {
  i &= 15;
#if defined(__x86_64__)
  if (__builtin_expect(!rt_has_pshufb, 0)) return table_slowly(t, i);
  __asm__("pshufb %1, %0" : "+x"(t) : "x"(i)); return t;
#elif defined(__aarch64__)
  return (Bytes)vqtbl1q_u8((uint8x16_t)t, (uint8x16_t)i);
#else
  Bytes r; for (int k = 0; k < 16; k++) r[k] = t[i[k]]; return r;
#endif
}
extern Bytes rt_table(Bytes t, Bytes i);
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
void rt_fn_drop(Fn *f) { Env *e = f->env; if (!e) return; e->type->drop(e); if (!e->heap) return; if (moving()) f->env = moved(e); else mem_free(e); }
void rt_fn_copy(Fn *o, Fn *f) {
  Fn r = *f;
  if (f->env) { r.env = rt_env_new(f->env->type, f->env->type->size); f->env->type->copy(r.env, f->env); }
  *o = r;
}
void rt_fn_leave(Fn *f) { Fn r; rt_fn_copy(&r, f); rt_fn_drop(f); *f = r; }

// ---- formatting

static void put(const char *p, size_t n) {
  Here *h = here();
  if (h->sn_ + n > h->sc_) { h->sc_ = (h->sn_ + n) * 2 + 64; h->sb_ = realloc(h->sb_, h->sc_); if (!h->sb_) die_oom(); }
  memcpy(h->sb_ + h->sn_, p, n); h->sn_ += n;
}
void rt_show_begin(void) { sn = 0; }
void rt_show_lit(const char *s) { put(s, strlen(s)); }
void rt_show_str(Str *s) { put(s->p, s->n); }
static void show_number(uint64_t v, int minus) {
  char b[24], *p = digits(b + sizeof b, v);
  if (minus) *--p = '-';
  put(p, b + sizeof b - p);
}
void rt_show_int(int64_t v) { show_number(v < 0 ? -(uint64_t)v : (uint64_t)v, v < 0); }
void rt_show_uint(uint64_t v) { show_number(v, 0); }
static void show_part(uint64_t v, uint64_t one, const char *unit) {
  show_number(v / one, 0);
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
// Writes to the standard error with one system call. Threads that log do not wait for each other: up to PIPE_BUF bytes stay in one piece in
// a pipe too, so only a longer text needs the lock for itself. It also takes the one of `stderr`, for panics and for C code.
#ifdef PTHREAD_RWLOCK_WRITER_NONRECURSIVE_INITIALIZER_NP
static pthread_rwlock_t err_lock = PTHREAD_RWLOCK_WRITER_NONRECURSIVE_INITIALIZER_NP;  // or a long text would wait until nobody logs
#else
static pthread_rwlock_t err_lock = PTHREAD_RWLOCK_INITIALIZER;
#endif
// If something is in the buffer of `stdout`, also from C code. `fflush` takes a lock to find out. What this thread wrote is seen for sure, and
// there is no order between it and what others are writing now.
static int out_waits(void) {
#ifdef __APPLE__
  return stdout->_p != stdout->_bf._base;
#else
  return __fpending(stdout) > 0;
#endif
}
static void err_write(const char *p, size_t n, const char *end) {
  if (out_waits()) fflush(stdout);
  int alone = n + 1 > PIPE_BUF; struct iovec v[2] = {{(char *)p, n}, {(char *)end, strlen(end)}};
  if (alone) { pthread_rwlock_wrlock(&err_lock); flockfile(stderr); } else pthread_rwlock_rdlock(&err_lock);
  for (int i = 0; i < 2;) {
    ssize_t k = writev(2, v + i, 2 - i);
    if (k < 0 && errno == EINTR) continue;
    if (k < 0) break;
    for (; i < 2 && (size_t)k >= v[i].iov_len; i++) k -= v[i].iov_len;
    if (i < 2) { v[i].iov_base = (char *)v[i].iov_base + k; v[i].iov_len -= k; }
  }
  if (alone) funlockfile(stderr);
  pthread_rwlock_unlock(&err_lock);
}
void rt_io_eprint(Str *s) { err_write(s->p, s->n, "\n"); }
void rt_show_eprint(void) { put("\n", 1); err_write(sb, sn, ""); }
void rt_show_crash(const char *pos) { put("", 1); rt_fail(pos, sb, sn - 1); }
void rt_show_fail(const char *pos) { fail_whole(); rt_show_crash(pos); }

// ---- capabilities

// `last_msg` stands instead of the text for `last_errno`.
static char *cstr(Str *s) { char *c = malloc(s->n + 1); if (!c) die_oom(); memcpy(c, s->p, s->n); c[s->n] = 0; return c; }
// The standard input has one buffer, so lines and pieces of it can be read in turn.
static pthread_mutex_t in_lock = PTHREAD_MUTEX_INITIALIZER;
static char in_buf[1 << 16];
static ssize_t in_at, in_end;
static int in_fill(void) {
  if (in_at < in_end) return 1;
  fflush(stdout); in_at = in_end = 0;
  if (stoppable) {
    struct pollfd p[2] = {{0, POLLIN, 0}, {stop_fd(), POLLIN, 0}}; if (p[1].fd >= 0) { block_begin(); while (poll(p, 2, -1) < 0 && errno == EINTR) {} block_end(); }
    if (p[1].revents) return 0;
  }
  do in_end = read(0, in_buf, sizeof in_buf); while (in_end < 0 && errno == EINTR);
  if (in_end < 0) { last_errno = errno; in_end = 0; }
  return in_end > 0;
}
int64_t rt_io_read_line(Str *o) {
  char *b = 0; size_t n = 0; int any = 0, done = 0;
  *o = (Str){"", 0, 0}; pthread_mutex_lock(&in_lock);
  while (!done && in_fill()) {
    char *p = in_buf + in_at, *e = memchr(p, '\n', in_end - in_at); size_t k = e ? (size_t)(e - p) : (size_t)(in_end - in_at);
    any = 1; done = e != 0; in_at += k + done;
    if (!(b = realloc(b, n + k + 1))) die_oom();
    memcpy(b + n, p, k); n += k;
  }
  pthread_mutex_unlock(&in_lock);
  if (any) { Str s = {b, n, 0}; rt_str_out(o, &s); }
  free(b); may_end(); return any;
}
void rt_io_read(Str *o, int64_t max) {
  *o = (Str){"", 0, 0}; last_errno = 0; last_msg = 0;
  if (max < 1) { last_errno = EINVAL; last_msg = "the size of a read must be at least 1"; return; }
  pthread_mutex_lock(&in_lock);
  if (in_fill()) {
    Str s = {in_buf + in_at, in_end - in_at < max ? in_end - in_at : max, 0};
    rt_str_out(o, &s); in_at += s.n;
  }
  pthread_mutex_unlock(&in_lock); may_end();
}
void rt_io_write(Str *s) {
  last_errno = 0; last_msg = 0;
  if (s->n ? fwrite(s->p, 1, s->n, stdout) < (size_t)s->n : fflush(stdout)) last_errno = errno;  // nothing to write: what waits has to go
}
void rt_exit(int64_t code) { fflush(stdout); exit((int)code); }
void rt_panic_at(Str *at, Str *s) { rt_panic(cstr(at), s); }
void rt_last_error(Str *o) {
  if (!last_errno) { *o = (Str){"", 0, 0}; return; }
  Str e = {(char *)(last_msg ? last_msg : strerror(last_errno)), 0, 0}; last_msg = 0; e.n = strlen(e.p); rt_str_copy(o, &e);
}
static void fail_with(int e, const char *msg) { last_errno = e; last_msg = msg; }

// ---- files under limits

// While a limited `Fs` runs an operation, each of its limits has a frame here: the folder that no link may leave, and the whole
// path that the operation is about. The second path of a rename has frames of its own.
typedef struct Frame { struct Frame *next; char *root, *full; int second; } Frame;
void rt_fs_enter(Str *root, Str *full, int64_t second) {
  Frame *f = malloc(sizeof *f); if (!f) die_oom();
  *f = (Frame){frames, cstr(root), cstr(full), second}; frames = f;
}
void rt_fs_leave(void) { Frame *f = frames; frames = f->next; free(f->root); free(f->full); free(f); }
// Whether a capability is the system's own, maybe with limits around it. The struct of a limit starts with the capability inside.
int64_t rt_fs_system(int64_t *cap, int64_t limit, int64_t native) {
  while (cap[1] == limit) cap = *(int64_t **)cap[0];
  return cap[1] == native;
}
// The folder in which the program started
static char *start; static pthread_once_t start_once = PTHREAD_ONCE_INIT;
static void find_start(void) { start = getcwd(0, 0); }
void rt_cwd(Str *o) { pthread_once(&start_once, find_start); Str s = {start ? start : "", start ? strlen(start) : 0, 0}; rt_str_copy(o, &s); }

#if defined(O_PATH)
#define FOLDER (O_PATH | O_DIRECTORY | O_CLOEXEC)
#elif defined(O_SEARCH)
#define FOLDER (O_SEARCH | O_DIRECTORY | O_CLOEXEC)
#else
#define FOLDER (O_RDONLY | O_DIRECTORY | O_CLOEXEC)
#endif
// Where an operation happens: a name in an open folder. Without limits this is the path as it came.
typedef struct { int fd; char *name; int flags; } At;
static void at_end(At *a) { int e = errno; if (a->fd != AT_FDCWD) close(a->fd); free(a->name); errno = e; }
static int under(const char *root, const char *path) {
  size_t n = strlen(root);
  if (n == 1) return path[0] == '/';
  return !strncmp(root, path, n) && (!path[n] || path[n] == '/');
}
// Goes from the open folder `root_fd` to `rest`, one part at a time and through links by hand, so that nothing can lead out of
// the folder, also when somebody changes links meanwhile. `mode`: 0 stops at a link in the last part, 1 follows it too, 2 opens
// the last part as a folder. Takes `root_fd`.
static int beneath(int root_fd, const char *root, const char *rest, int mode, At *a) {
  int *open_ = malloc(sizeof *open_), n = 1, links = 0, ok = 0; char *todo = strdup(rest), *name = 0;
  if (!open_ || !todo) die_oom();
  open_[0] = root_fd;
  for (;;) {
    char *p = todo; while (*p == '/') p++;
    size_t k = strcspn(p, "/"); free(name); name = strndup(p, k); if (!name) die_oom();
    char *after = p + k; while (*after == '/') after++;
    if (!k) { free(name); name = strdup("."); if (!name) die_oom(); ok = 1; break; }
    int last = !*after;
    if (!strcmp(name, ".")) { memmove(todo, after, strlen(after) + 1); continue; }
    if (!strcmp(name, "..")) {
      if (n == 1) goto out;
      close(open_[--n]); memmove(todo, after, strlen(after) + 1); continue;
    }
    char to[4097]; ssize_t t = last && mode == 0 ? -1 : readlinkat(open_[n - 1], name, to, sizeof to - 1);
    if (t >= 0) {
      to[t] = 0; char *go = to;
      if (++links > 40) { last_errno = ELOOP; goto end; }
      if (*to == '/') {
        if (!under(root, to)) goto out;
        while (n > 1) close(open_[--n]);
        go += strlen(root);
      }
      size_t size = strlen(go) + strlen(after) + 2; char *next = malloc(size); if (!next) die_oom();
      snprintf(next, size, "%s/%s", go, after); free(todo); todo = next; continue;
    }
    if (last && mode != 2) { ok = 1; break; }
    int fd = openat(open_[n - 1], name, FOLDER | O_NOFOLLOW);
    if (fd < 0) { last_errno = errno; goto end; }
    open_ = realloc(open_, (n + 1) * sizeof *open_); if (!open_) die_oom();
    open_[n++] = fd; memmove(todo, after, strlen(after) + 1);
  }
  goto end;
out:
  fail_with(EACCES, "a link leads out of what the limit of this capability allows");
end:
  if (ok) { a->fd = open_[--n]; a->name = name; name = 0; a->flags = 1; }
  while (n > 0) close(open_[--n]);
  free(open_); free(todo); free(name); return ok;
}
static int at_path(Str *path, int second, int follow, At *a) {
  last_errno = 0; last_msg = 0;
  if (memchr(path->p, 0, path->n)) { last_errno = EINVAL; return 0; }
  Frame *done = 0; int fd = -1;
  // From the shortest root to the longest. All of them are above the path.
  for (;;) {
    Frame *best = 0;
    for (Frame *f = frames; f; f = f->next)
      if (f->second == second && (!done || strlen(f->root) > strlen(done->root)) && (!best || strlen(f->root) < strlen(best->root))) best = f;
    if (!best) break;
    if (!done) { fd = open(best->root, FOLDER); if (fd < 0) { last_errno = errno; return 0; } }
    else {
      if (!beneath(fd, done->root, best->root + strlen(done->root), 2, a)) return 0;
      fd = a->fd; free(a->name);
    }
    done = best;
  }
  if (done) return beneath(fd, done->root, done->full + strlen(done->root), follow, a);
  *a = (At){AT_FDCWD, cstr(path), 0}; return 1;
}
static int at_open(Str *path, int flags) {
  At a; if (!at_path(path, 0, 1, &a)) return -1;
  int fd = openat(a.fd, a.name, flags | O_CLOEXEC | (a.flags ? O_NOFOLLOW : 0), 0666);
  if (fd < 0) last_errno = errno;
  at_end(&a); return fd;
}

void rt_fs_read(Str *o, Str *path) {
  *o = (Str){"", 0, 0};
  int fd = at_open(path, O_RDONLY); if (fd < 0) return;
  size_t n = 0, cap = 0; char *b = 0; struct stat st;
  if (!fstat(fd, &st) && S_ISREG(st.st_mode) && st.st_size > 0) {  // the usual case, with nothing to copy
    Catch *c = no_room(st.st_size); if (c) { close(fd); over_limit(c); }
    Str r = new_str_loose(st.st_size);
#ifdef MADV_HUGEPAGE
    // Large pages: otherwise the system interrupts the copy at every 4 KB of new memory.
    if (r.n >= 8 << 20) { uintptr_t a = ((uintptr_t)r.p + 4095) & ~4095UL; madvise((void *)a, ((uintptr_t)r.p + r.n - a) & ~4095UL, MADV_HUGEPAGE); }
#endif
    while ((int64_t)n < r.n) {
      ssize_t k = read(fd, r.p + n, r.n - n);
      if (k > 0) n += k; else if (!k) break; else if (errno != EINTR) { last_errno = errno; break; }
    }
    close(fd); r.n = n;
    if (last_errno || !n) rt_str_drop(&r); else *o = r;
    return;
  }
  for (;;) {
    if (cap - n < 65536) {
      cap = cap * 2 + 65536; Catch *c = no_room(cap); if (c) { close(fd); free(b); over_limit(c); }
      b = realloc(b, cap); if (!b) die_oom();
    }
    ssize_t k = read(fd, b + n, cap - n);
    if (k > 0) n += k; else if (!k) break; else if (errno != EINTR) { last_errno = errno; break; }
  }
  close(fd);
  if (!last_errno) { Str r = {b, n, 0}; rt_str_out(o, &r); }
  free(b);
}
// All files that are mapped at the moment, for the signal handler. `all` links them.
static Mapping *_Atomic mapped; static pthread_mutex_t mapped_lock = PTHREAD_MUTEX_INITIALIZER;
static void lost(int sig, siginfo_t *i, void *u) {
  char *p = i->si_addr; (void)u;
  for (Mapping *m = mapped; m; m = m->all) if (p >= m->p && p < m->p + m->n) {
    if (!ftrylockfile(stdout)) fflush(stdout);  // what was printed before
    static const char a[] = "panic: ", b[] = " became shorter while it was mapped\n";
    ssize_t k = write(2, a, sizeof a - 1); k = write(2, m->name, strlen(m->name)); k = write(2, b, sizeof b - 1); (void)k;
    _exit(101);
  }
  signal(sig, SIG_DFL);  // something else, which happens again now
}
static void unmap(Mapping *m) {
  pthread_mutex_lock(&mapped_lock);
  for (Mapping *k = m; k; k = k->next) for (Mapping *_Atomic *q = &mapped; *q; q = (Mapping *_Atomic *)&(*q)->all) if (*q == k) { *q = k->all; break; }
  pthread_mutex_unlock(&mapped_lock);
  while (m) { Mapping *n = m->next; munmap(m->p, m->n); free(m->name); free(m); m = n; }
}
void rt_fs_map(Str *o, Str *path) {
  *o = (Str){"", 0, 0};
  struct stat st; int fd = current ? at_open(path, O_RDONLY) : -1;
  if (current && fd < 0) return;
  if (fd < 0 || fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_size <= 0) { if (fd >= 0) close(fd); rt_fs_read(o, path); return; }
  void *p = mmap(0, st.st_size, PROT_READ, MAP_PRIVATE, fd, 0); close(fd);
  if (p == MAP_FAILED) { rt_fs_read(o, path); return; }
  Mapping *m = calloc(1, sizeof *m); if (!m) die_oom();
  m->p = p; m->n = st.st_size; m->name = cstr(path);
  pthread_mutex_lock(&mapped_lock);
  static int ready; if (!ready) { ready = 1; struct sigaction s = {0}; s.sa_sigaction = lost; s.sa_flags = SA_SIGINFO; sigemptyset(&s.sa_mask); sigaction(SIGBUS, &s, 0); }
  m->all = mapped; mapped = m;
  pthread_mutex_unlock(&mapped_lock);
  pthread_mutex_lock(&current->lock); m->next = current->maps; current->maps = m; pthread_mutex_unlock(&current->lock);
  *o = (Str){p, st.st_size, 0};
}
void rt_fs_write(Str *path, Str *data) {
  int fd = at_open(path, O_WRONLY | O_CREAT | O_TRUNC); if (fd < 0) return;
  for (int64_t n = 0; n < data->n;) {
    ssize_t k = write(fd, data->p + n, data->n - n);
    if (k >= 0) n += k; else if (errno != EINTR) { last_errno = errno; break; }
  }
  if (close(fd) && !last_errno) last_errno = errno;
}
int64_t rt_clock_mono(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }
int64_t rt_clock_now(void) { struct timespec t; clock_gettime(CLOCK_REALTIME, &t); return t.tv_sec * 1000000000LL + t.tv_nsec; }
enum { SLICE = 20000000 };
static int (*sleep_in_task)(int64_t);  // set with the first task, so that programs without tasks do not need the rest
void rt_clock_sleep(int64_t ns) {
  if (ns <= 0 || (sleep_in_task && sleep_in_task(ns))) return;
  // A crash inside the same catch ends this, so it looks from time to time.
  int64_t now = rt_clock_mono(), end = ns > INT64_MAX - now ? INT64_MAX : now + ns;
  for (int near; near = may_end(), ns > 0; ns = end - rt_clock_mono()) {
    int fd = stop_fd(); if (near && ns > SLICE) ns = SLICE;
    struct timespec t = {ns / 1000000000, ns % 1000000000};
    if (fd < 0) { nanosleep(&t, 0); if (!near) return; }
    else { fd_set all; FD_ZERO(&all); FD_SET(fd, &all); pselect(fd + 1, &all, 0, 0, &t, 0); }
  }
}
static int g_argc; static char **g_argv;
#ifdef __linux__
// Containers are often limited to a share of the time instead of to some cores. Every folder above the program's own can have such a limit.
// The lockdown asks first, because later the program may not be able to read these files.
static _Atomic int64_t known_limit;
static int64_t read_limit(void) {
  int64_t cores = 1 << 20;
  char line[4096], path[4200]; FILE *f = fopen("/proc/self/cgroup", "r");
  if (!f) return cores;
  char *at = 0; while (!at && fgets(line, sizeof line, f)) if (!strncmp(line, "0::/", 4)) at = line + 3;
  fclose(f);
  if (!at) return cores;
  at[strcspn(at, "\n")] = 0;
  for (;;) {
    long long quota, period; snprintf(path, sizeof path, "/sys/fs/cgroup%s/cpu.max", at);
    if ((f = fopen(path, "r"))) { if (fscanf(f, "%lld %lld", &quota, &period) == 2 && period > 0 && quota / period < cores) cores = quota / period; fclose(f); }
    char *cut = strrchr(at, '/'); if (!cut) break;
    *cut = 0;
  }
  return cores < 1 ? 1 : cores;
}
static int64_t time_limit(void) { if (!known_limit) known_limit = read_limit(); return known_limit; }
#endif
int64_t rt_env_cores(void) {
#ifdef __linux__
  cpu_set_t set; if (!sched_getaffinity(0, sizeof set, &set)) { int64_t n = CPU_COUNT(&set), most = time_limit(); return n < most ? n : most; }
#endif
  long n = sysconf(_SC_NPROCESSORS_ONLN); return n < 1 ? 1 : n;
}
int64_t rt_env_argc(void) { return g_argc; }
void rt_env_arg(Str *o, int64_t i) { Str s = {g_argv[i], strlen(g_argv[i]), 0}; rt_str_copy(o, &s); }
void rt_env_program(Str *o) {
  char *p = 0;
#ifdef __APPLE__
  uint32_t n = 0; _NSGetExecutablePath(0, &n); char *raw = malloc(n + 1); if (!raw) die_oom();
  if (!_NSGetExecutablePath(raw, &n)) p = realpath(raw, 0);
  free(raw);
#else
  p = realpath("/proc/self/exe", 0);
#endif
  Str s = {p ? p : "", p ? strlen(p) : 0, 0}; rt_str_out(o, &s); free(p);
}
void rt_env_platform(Str *o) {
#ifdef __APPLE__
#define OS "macos-"
#else
#define OS "linux-"
#endif
#ifdef __x86_64__
  static char p[] = OS "x86_64";
#else
  static char p[] = OS "aarch64";
#endif
  Str s = {p, sizeof p - 1, 0}; rt_str_copy(o, &s);
}
int64_t rt_env_has(Str *k) { char *c = cstr(k); int64_t r = getenv(c) != 0; free(c); return r; }
void rt_env_get(Str *o, Str *k) { char *c = cstr(k), *v = getenv(c); free(c); Str s = {v ? v : "", v ? strlen(v) : 0, 0}; rt_str_copy(o, &s); }
// Up to 2^53, a whole number is exact, and so is a power of ten up to 10^22. One division of the two then gives the nearest number.
// `strtod` takes all others.
double rt_parse_f64(Str *s) {
  const char *p = s->p, *end = p + s->n, *dot = 0; int minus = p < end && *p == '-'; uint64_t u = 0; double one = 1;
  const char *from = p += minus;
  for (; p < end && ((*p == '.' && !dot) || (*p >= '0' && *p <= '9')); p++) { if (*p == '.') dot = p; else { u = u * 10 + (*p - '0'); if (dot) one *= 10; } }
  if (p == end && p - from > !!dot && p - from < 20 && u <= 1ull << 53) { last_errno = 0; return (minus ? -(double)u : (double)u) / one; }
  char *c = cstr(s), *e; double d = strtod(c, &e); last_errno = e == c || e < c + s->n ? EINVAL : 0; free(c); return d;
}
int64_t rt_failed(void) { return last_errno != 0; }
/* What went wrong, in the order of `KINDS` in the prelude */
int64_t rt_error_kind(void) {
  switch (last_errno) {
    case EACCES: case EPERM: case EROFS: return 1;
    case ENOENT: return 2;
    case EEXIST: case ENOTEMPTY: return 3;
    case ETIMEDOUT: return 4;
    case ECONNREFUSED: return 5;
    case EPIPE: case ECONNRESET: case ENOTCONN: case EBADF: return 6;
    case -1: return 7;  // only from `tls.c`
    default: return 0;
  }
}

// ---- tasks: many on few threads

#if defined(__SANITIZE_ADDRESS__)
#define FIBER_ASAN
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define FIBER_ASAN
#endif
#endif
#ifdef FIBER_ASAN
void __sanitizer_start_switch_fiber(void **fake, const void *bottom, size_t size);
void __sanitizer_finish_switch_fiber(void *fake, const void **bottom, size_t *size);
#endif

// One end of a wait. It stands on the stack of whoever waits, in the line that it waits in, until somebody takes it out.
typedef struct Wait { struct Wait *next, *prev; struct Task *task; pthread_cond_t *cond; int queued, changes; int64_t turn; } Wait;
typedef struct Line { Wait *first, *last; int64_t turns; } Line;

// `from` is the scheduler of the task that opened the scope. `most` is how many tasks run at once, or 0, and `busy` how many do. The others are in `later`. A task that waits for the result of another one in `back` needs a place again.
typedef struct Later { struct Later *next; void (*run)(Fn *); Fn f; int quiet, last; struct Chan *result; const char *place; } Later;
typedef struct Scope { Catch *in; pthread_mutex_t lock; Line ended; int64_t running; int threads, owner; struct Pool *pool, *from; struct Thread *done; int64_t most, busy; Line back; Later *later, **later_end; } Scope;
// Stands at the top of its own stack.
typedef struct Task {
  struct Task *next; void *sp; char *low; Scope *in; struct Pool *pool; int64_t id; void (*run)(Fn *); Fn f; int quiet, last; struct Chan *result; _Atomic(struct Held *) held;
  int64_t conn; struct Desc *desc; int fd, again, why, keeps; int64_t limit, gives;  // for a task that has a connection, see `rt_net_again`
  const char *place;  // where it was started, in tests
  char mine[offsetof(Here, runner_)];
#ifdef FIBER_ASAN
  void *fake;
#endif
} Task;

typedef struct { Task *first, *last; _Atomic int64_t count; pthread_mutex_t lock; } Queue;
// Where the system tells about sockets. There is one for each core, and most of the time it belongs to one runner. That one runs the tasks that wait
// for these sockets, so that they stay in one thread. Others only take them when it falls behind.
typedef struct Poll {
  _Alignas(128) Queue q; _Atomic int share;  // the tasks whose sockets have news, and whether others may help
  int64_t ran, looked, pace;  // how many it ran since the last look, when that was, and how long one takes
  _Alignas(128) int fd, kick; _Atomic int count; struct Poll *next;  // with `count` sockets
} Poll;
typedef struct Runner {
  _Alignas(128) _Atomic(Task *) soon;  // what the running task made ready last. It goes next, because its data is still near
  _Atomic int calm;  // how many times it may fill `soon` before it wakes somebody again
  Queue q; int ahead;  // the others that are ready, and how many of them go before `soon`
  Task *stacks; int stack_count;  // used last here, so they are still near
  _Atomic(Poll *) poll; Queue *into;  // `into` is set while it looks at `poll` or at the timers
  void *sp; Task *now; pthread_mutex_t *unlock; Task *dead, *again;  // what to do after the switch away from a task
  _Atomic int64_t turn; int64_t seen; int same; _Atomic int stuck, look;  // for the watcher. `look` asks to look at everything that is ready
  pthread_cond_t wake; struct Runner *asleep; int woken, number; uint32_t dice;
  struct Pool *pool;  // of a thread that asks a scheduler written in Water
#ifdef FIBER_ASAN
  void *fake; const void *bottom; size_t size;
#endif
} Runner;

enum { STACK = 1 << 20, STACKS = 32, MAX_RUNNERS = 1 << 15, HOT_STACKS = 256 };
static Runner *runners[MAX_RUNNERS]; static _Atomic int runner_count;
static Queue outside = {.lock = PTHREAD_MUTEX_INITIALIZER};  // tasks that other threads made ready
static int cores; static int64_t page; enum { CPU_MOST = 1024 };
// Under `idle_lock`: runners that sleep, and how many are neither asleep nor stuck.
static pthread_mutex_t idle_lock = PTHREAD_MUTEX_INITIALIZER;
// Those that have a `Poll` sleep there, and are in `near`.
static Runner *asleep, *near; static _Atomic int active; static _Atomic int resting, looking;
static Runner *polling;  // the one that also looks at the clock
static Poll *polls[CPU_MOST], *poll_free; static _Atomic int poll_count, desc_count;
static _Atomic int vain;  // how often in a row somebody looked for work and found none
static _Atomic int64_t poll_until;  // when the worker that waits for the system looks up again
static pthread_once_t tasks_once = PTHREAD_ONCE_INIT;
static pthread_cond_t watcher = PTHREAD_COND_INITIALIZER; static int watcher_rests;

void rt_switch(void **from, void *to);
#ifdef __APPLE__
#define SYM(x) "_" NAME(x)
#define KIND(x) ".private_extern _" NAME(x) "\n"
#elif defined(__aarch64__)
#define SYM(x) NAME(x)
#define KIND(x) ".hidden " NAME(x) "\n.type " NAME(x) ", %function\n"
#else
#define SYM(x) NAME(x)
#define KIND(x) ".hidden " NAME(x) "\n.type " NAME(x) ", @function\n"
#endif
#if defined(__aarch64__)
__asm__(".text\n.p2align 4\n.globl " SYM(rt_switch) "\n" KIND(rt_switch) SYM(rt_switch) ":\n.cfi_startproc\n"
  "stp x29, x30, [sp, #-160]!\n.cfi_def_cfa_offset 160\n.cfi_offset 29, -160\n.cfi_offset 30, -152\n"
  "stp x19, x20, [sp, #16]\nstp x21, x22, [sp, #32]\nstp x23, x24, [sp, #48]\nstp x25, x26, [sp, #64]\nstp x27, x28, [sp, #80]\n"
  "stp d8, d9, [sp, #96]\nstp d10, d11, [sp, #112]\nstp d12, d13, [sp, #128]\nstp d14, d15, [sp, #144]\n"
  "mov x9, sp\nstr x9, [x0]\nmov sp, x1\n"
  "ldp x19, x20, [sp, #16]\nldp x21, x22, [sp, #32]\nldp x23, x24, [sp, #48]\nldp x25, x26, [sp, #64]\nldp x27, x28, [sp, #80]\n"
  "ldp d8, d9, [sp, #96]\nldp d10, d11, [sp, #112]\nldp d12, d13, [sp, #128]\nldp d14, d15, [sp, #144]\n"
  "ldp x29, x30, [sp], #160\n.cfi_def_cfa_offset 0\nret\n.cfi_endproc\n"
  ".p2align 4\n.globl " SYM(rt_task_entry) "\n" KIND(rt_task_entry) SYM(rt_task_entry) ":\n.cfi_startproc\n.cfi_undefined x30\nmov x0, x19\nblr x20\nbrk #1\n.cfi_endproc\n");
static void *first_frame(char *top, Task *t, void (*f)(Task *), void (*entry)(void)) {
  void **s = (void **)(top - 160); memset(s, 0, 160); s[1] = (void *)entry; s[2] = t; s[3] = (void *)f; return s;
}
#elif defined(__x86_64__)
__asm__(".text\n.p2align 4\n.globl " SYM(rt_switch) "\n" KIND(rt_switch) SYM(rt_switch) ":\n.cfi_startproc\n"
  "pushq %rbp\n.cfi_def_cfa_offset 16\n.cfi_offset 6, -16\npushq %rbx\npushq %r12\npushq %r13\npushq %r14\npushq %r15\nsubq $8, %rsp\n.cfi_def_cfa_offset 64\n"
  "stmxcsr (%rsp)\nfnstcw 4(%rsp)\nmovq %rsp, (%rdi)\nmovq %rsi, %rsp\nldmxcsr (%rsp)\nfldcw 4(%rsp)\n"
  "addq $8, %rsp\npopq %r15\npopq %r14\npopq %r13\npopq %r12\npopq %rbx\npopq %rbp\n.cfi_def_cfa_offset 8\nretq\n.cfi_endproc\n"
  ".p2align 4\n.globl " SYM(rt_task_entry) "\n" KIND(rt_task_entry) SYM(rt_task_entry) ":\n.cfi_startproc\n.cfi_undefined 16\nmovq %rbx, %rdi\ncallq *%r12\nud2\n.cfi_endproc\n");
static void *first_frame(char *top, Task *t, void (*f)(Task *), void (*entry)(void)) {
  void **s = (void **)(top - 64); memset(s, 0, 64);
  uint32_t sse; uint16_t fpu; __asm__("stmxcsr %0\nfnstcw %1" : "=m"(sse), "=m"(fpu));
  memcpy(s, &sse, 4); memcpy((char *)s + 4, &fpu, 2); s[4] = (void *)f; s[5] = t; s[7] = (void *)entry; return s;
}
#else
#error "tasks need rt_switch for this kind of processor"
#endif
void rt_task_entry(void);

static NOINLINE Runner *runner(void) { return here()->runner_; }
// The task that runs here, if it can be parked. Below a C function that called back into Water it cannot, because that C code may
// have remembered which thread it is on.
static NOINLINE Task *parkable(void) { Here *h = here(); return h->runner_ && !h->callbacks_ ? h->runner_->now : 0; }

// ---- stacks

static pthread_mutex_t stack_lock = PTHREAD_MUTEX_INITIALIZER; static Task *hot; static _Atomic int hot_count; static int hot_least;
static char **chunks; static int chunk_count, chunk_room;  // all of them, `STACKS` at a time
static char **cold; static int64_t cold_count, cold_room;  // the lower ends of stacks without memory
static Task *top_of(char *low) { return (Task *)(((uintptr_t)low + STACK - sizeof(Task)) & ~(uintptr_t)63); }
static void stack_cold(char *low) {  // under `stack_lock`
  if (cold_count == cold_room) { cold_room = cold_room ? 2 * cold_room : 64; cold = realloc(cold, cold_room * sizeof *cold); if (!cold) die_oom(); }
  cold[cold_count++] = low;
}
static Task *stack_new(void) {
  Runner *w = runner(); if (w && w->stacks) { Task *t = w->stacks; w->stacks = t->next; w->stack_count--; return t; }
  pthread_mutex_lock(&stack_lock);
  Task *t = hot;
  if (t) { hot = t->next; if (--hot_count < hot_least) hot_least = hot_count; }
  else {
    if (!cold_count) {
      int flags = MAP_PRIVATE | MAP_ANON | MAP_NORESERVE;
#ifdef MAP_STACK
      flags |= MAP_STACK;
#endif
      char *m = mmap(0, (size_t)STACK * STACKS, PROT_READ | PROT_WRITE, flags, -1, 0);
      if (m == MAP_FAILED) { fprintf(stderr, "cannot start a task: %s\n", strerror(errno)); exit(1); }
#ifdef MADV_NOHUGEPAGE
      madvise(m, (size_t)STACK * STACKS, MADV_NOHUGEPAGE);
#endif
      if (chunk_count == chunk_room) { chunk_room = chunk_room ? 2 * chunk_room : 64; chunks = realloc(chunks, chunk_room * sizeof *chunks); if (!chunks) die_oom(); }
      chunks[chunk_count++] = m;
      for (int i = STACKS - 1; i >= 0; i--) {
        char *low = m + (size_t)i * STACK; int e = -1;
#ifdef __linux__
        e = madvise(low, page, 102);  // MADV_GUARD_INSTALL, which does not split the mapping
#endif
        if (e && mprotect(low, page, PROT_NONE)) { fprintf(stderr, "cannot start a task: %s\n", strerror(errno)); exit(1); }
        stack_cold(low);
      }
    }
    char *low = cold[--cold_count]; t = top_of(low); t->low = low;
  }
  pthread_mutex_unlock(&stack_lock);
  return t;
}
static void stack_free(Task *t) {
  Runner *w = runner(); if (w && !w->pool && w->stack_count < 16) { t->next = w->stacks; w->stacks = t; w->stack_count++; return; }
  pthread_mutex_lock(&stack_lock); hot_count++; t->next = hot; hot = t; pthread_mutex_unlock(&stack_lock);
}
// Gives back the memory of stacks that nobody needed since the last call.
static void stacks_cool(void) {
  pthread_mutex_lock(&stack_lock);
  int n = hot_least < hot_count - HOT_STACKS ? hot_least : hot_count - HOT_STACKS; Task *t = 0;
  n = n > 0 ? n / 4 + 1 : 0;
  for (int i = 0; i < n; i++) { Task *k = hot; hot = k->next; k->next = t; t = k; }
  hot_count -= n; hot_least = hot_count;
  pthread_mutex_unlock(&stack_lock);
  while (t) {
    // All of it, also the page with the `Task`
    Task *next = t->next; char *low = t->low;
#ifdef __APPLE__
    madvise(low + page, STACK - page, MADV_FREE);
#else
    madvise(low + page, STACK - page, MADV_DONTNEED);
#endif
    pthread_mutex_lock(&stack_lock); stack_cold(low); pthread_mutex_unlock(&stack_lock);
    t = next;
  }
}

// ---- who runs where

static void wake_one(void);
static inline void relax(void) {
#ifdef __x86_64__
  __asm__ volatile("pause");
#else
  __asm__ volatile("yield");
#endif
}
static void push(Queue *q, Task *first, Task *last, int64_t n) {
  last->next = 0;
  pthread_mutex_lock(&q->lock);
  if (q->last) q->last->next = first; else q->first = first;
  q->last = last; q->count += n;
  pthread_mutex_unlock(&q->lock);
}
static void pool_ready(Task *t);
static void ready(Task *t) {
  if (t->pool) { pool_ready(t); return; }
  Runner *w = runner();
  if (w && w->into) { push(w->into, t, t, 1); return; }
  if (w && w->now && !w->pool) {
    t = atomic_exchange(&w->soon, t);
    if (t) push(&w->q, t, t, 1);
    // Two tasks that wait for each other have no work for a third one.
    else if (w->calm > 0) { w->calm--; return; }
    else if (vain > 8) w->calm = vain < 100 ? vain * 10 : 1000;
  }
  else push(w && !w->pool ? &w->q : &outside, t, t, 1);
  wake_one();
}
static Task *take_soon(Runner *w) { return w->soon ? atomic_exchange(&w->soon, 0) : 0; }
static Task *pop(Queue *q) {
  if (!q->count) return 0;
  pthread_mutex_lock(&q->lock);
  Task *t = q->first;
  if (t) { q->first = t->next; if (!q->first) q->last = 0; q->count--; }
  pthread_mutex_unlock(&q->lock);
  return t;
}
// Takes half of what is there. A single task only goes with `all`, because its worker is about to run it.
static Task *steal(Queue *from, int all, Queue *to) {
  if (from->count < 2 - all) return 0;
  Task *t = 0, *rest = 0, *end = 0; int64_t n = 0;
  pthread_mutex_lock(&from->lock);
  if (from->count >= 2 - all) {
    n = (from->count + 1) / 2; if (n > 128) n = 128;
    t = end = from->first; for (int64_t i = 1; i < n; i++) end = end->next;
    from->first = end->next; if (!from->first) from->last = 0;
    from->count -= n; rest = t->next;
  }
  pthread_mutex_unlock(&from->lock);
  if (n > 1) push(to, rest, end, n - 1);
  return t;
}
// Takes the share of one worker from `outside`. Those tasks go before all that `w` has, and then one of its own does. Behind them they would wait for a
// whole round, which can take long if pairs of tasks keep waking each other.
static Task *take_share(Runner *w) {
  if (!outside.count) return 0;
  pthread_mutex_lock(&outside.lock);
  int64_t n = (outside.count + cores - 1) / cores; if (n > 128) n = 128;
  Task *t = outside.first, *end = t; for (int64_t i = 1; i < n; i++) end = end->next;
  if (t) { outside.first = end->next; if (!outside.first) outside.last = 0; outside.count -= n; }
  pthread_mutex_unlock(&outside.lock);
  if (n > 1) {
    pthread_mutex_lock(&w->q.lock);
    end->next = w->q.first; if (!end->next) w->q.last = end;
    w->q.first = t->next; w->q.count += n - 1;
    pthread_mutex_unlock(&w->q.lock);
  }
  if (t) w->ahead = n;
  return t;
}
// Gives all of them to anybody.
static void give(Queue *q) {
  if (!q->count) return;
  pthread_mutex_lock(&q->lock);
  Task *a = q->first, *b = q->last; int64_t n = q->count; q->first = q->last = 0; q->count = 0;
  pthread_mutex_unlock(&q->lock);
  if (n) push(&outside, a, b, n);
}
static Task *look_around(Runner *w) {
  Task *t = steal(&outside, 1, &w->q); int n = runner_count;
  w->dice = w->dice * 1664525 + 1013904223;
  for (int i = 0, at = w->dice % n; i < n && !t; i++, at = at + 1 == n ? 0 : at + 1) {
    Runner *v = runners[at]; if (v == w) continue;
    int stuck = v->stuck; Poll *p = v->poll; t = steal(&v->q, stuck, &w->q);
    if (!t && p && (p->share || stuck)) t = steal(&p->q, stuck, &w->q);
  }
  return t;
}
// Takes a single task whose worker does not get to it, because the one that runs there goes on and on.
static Task *steal_late(void) {
  int64_t start = 0;
  for (int i = 0, n = runner_count; i < n; i++) {
    Runner *v = runners[i]; int64_t turn = v->turn;
    if (!v->soon && !v->q.count) continue;
    if (!start) start = rt_clock_mono();
    while ((v->soon || v->q.count) && v->turn == turn) {
      if (v->stuck || rt_clock_mono() - start > 5000) { Task *t = pop(&v->q); if (t || (t = take_soon(v))) return t; }
      relax();
    }
  }
  return 0;
}
static int any_ready(void) {
  if (outside.count) return 1;
  for (int i = 0, n = runner_count; i < n; i++) {
    Runner *v = runners[i]; Poll *p = v->poll;
    if (v->q.count || (v->stuck && v->soon) || (p && p->share && p->q.count > 1)) return 1;
  }
  return 0;
}
static void *runner_main(void *p);
static Runner *runner_alloc(void) { void *p; if (posix_memalign(&p, 128, sizeof(Runner))) die_oom(); return memset(p, 0, sizeof(Runner)); }
static void runner_new(void) {  // under `idle_lock`
  int n = runner_count; if (n == MAX_RUNNERS) return;
  Runner *w = runner_alloc();
  pthread_mutex_init(&w->q.lock, 0); pthread_cond_init(&w->wake, 0); w->number = n; w->dice = n * 7919 + 1;
  runners[n] = w; runner_count = n + 1; active++;
  pthread_attr_t a; pthread_t th; pthread_attr_init(&a); pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED); pthread_attr_setstacksize(&a, 1 << 18);
  int e = pthread_create(&th, &a, runner_main, w); pthread_attr_destroy(&a);
  if (!e) return;
  runner_count = n; active--; free(w);
  if (!n) { fprintf(stderr, "cannot start a task: %s\n", strerror(e)); exit(1); }
}
static void poll_kick(Poll *p); static void poll_look(int fd, int64_t ns); static void timers_run(void);
static void watcher_wake(void) { if (watcher_rests) { watcher_rests = 0; pthread_cond_signal(&watcher); } }
static void wake_far(void) { Runner *w = asleep; asleep = w->asleep; w->woken = 1; active++; resting--; pthread_cond_signal(&w->wake); }
// Somebody has to look for work, if nobody does and there is a core for it.
static void wake_more(void) {
  pthread_mutex_lock(&idle_lock);
  if (active < cores) {
    if (near) { Runner *w = near; near = w->asleep; w->woken = 1; active++; resting--; poll_kick(w->poll); }
    else if (asleep) wake_far();
    else runner_new();
  }
  watcher_wake();
  pthread_mutex_unlock(&idle_lock);
}
// Under `idle_lock`: a runner that has no `Poll` takes the free one as soon as it sleeps.
static void poll_leave(Poll *p) { p->next = poll_free; poll_free = p; if (asleep) wake_far(); else runner_new(); }
static void wake_one(void) { if (!looking && active < cores) wake_more(); }

// Around calls that may take long and do not park the task. Another thread takes the place of this one.
static void block_begin(void) {
  Runner *w = runner(); int no = 0;
  if (w && w->now && !w->pool && atomic_compare_exchange_strong(&w->stuck, &no, 1)) {
    pthread_mutex_lock(&idle_lock); active--; pthread_mutex_unlock(&idle_lock);
    if (any_ready()) wake_one();
  }
}
static void unstick(Runner *w) { pthread_mutex_lock(&idle_lock); w->stuck = 0; active++; pthread_mutex_unlock(&idle_lock); }
static void block_end(void) { Runner *w = runner(); if (w && w->now && w->stuck) unstick(w); }

// Looks every millisecond while anybody works. When a task goes on for so long, the others of its runner go elsewhere. One that did not wait for
// 10 ms counts as stuck, whatever it does. Its runner loses its sockets to another one then.
static void *watch(void *p) {
#ifdef __APPLE__
  int queue = kqueue(); fcntl(queue, F_SETFD, FD_CLOEXEC);
#endif
  for (int tick = 1;; tick++) {
    struct timespec t = {0, 1000000};
#ifdef __APPLE__
    struct kevent none; kevent(queue, 0, 0, &none, 1, &t);  // `nanosleep` would take 10 ms for this
#else
    nanosleep(&t, 0);
#endif
    if (tick % 160 == 0) { stacks_cool(); pages_cool(); }
    int on = 0, late = 0; Poll *all[16];
    pthread_mutex_lock(&idle_lock);
    for (int i = 0, n = runner_count; i < n; i++) {
      Runner *w = runners[i]; w->look = 1; int64_t turn = w->turn; int no = 0, was = w->stuck; Poll *k = w->poll;
      w->same = turn & 1 && turn == w->seen ? w->same + 1 : 0; w->seen = turn;
      if (k && was && w->same) { w->poll = 0; give(&k->q); poll_leave(k); }
      else if (k && w->same && late < 16) all[late++] = k;
      if (w->same >= 10 && atomic_compare_exchange_strong(&w->stuck, &no, 1)) { active--; w->calm = vain = 0; }
      if (w->stuck && w->poll) on = 1;
      // The same for the tasks behind this one: at full load nobody would come to take them.
      if (was && w->same) { Task *t = take_soon(w); if (t) push(&outside, t, t, 1); give(&w->q); }
    }
    if (!on && !active && hot_count <= HOT_STACKS && page_count <= KEEP_LONG && !any_ready()) { watcher_rests = 1; while (watcher_rests) pthread_cond_wait(&watcher, &idle_lock); }
    pthread_mutex_unlock(&idle_lock);
    timers_run();
    for (int i = 0; i < late; i++) { poll_look(all[i]->fd, 0); give(&all[i]->q); }
    if (active < cores && any_ready()) wake_more();
  }
  return p;
}

static NOINLINE void leave_task(Task *t) {
  Here *h = here(); memcpy(t->mine, h, offsetof(Here, runner_)); memset(h, 0, offsetof(Here, runner_));
}
static NOINLINE void enter_task(Task *t) { memcpy(here(), t->mine, offsetof(Here, runner_)); }
static NOINLINE void switch_out(Task *t, int dying) {
  Runner *w = runner();
#ifdef FIBER_ASAN
  __sanitizer_start_switch_fiber(dying ? 0 : &t->fake, w->bottom, w->size);
#else
  (void)dying;
#endif
  rt_switch(&t->sp, w->sp);
}
static NOINLINE void switched_in(Task *t) {
#ifdef FIBER_ASAN
  Runner *w = runner(); __sanitizer_finish_switch_fiber(t->fake, &w->bottom, &w->size);
#endif
  enter_task(t);
}
// Lets others run until somebody calls `ready` for this task. The worker gives back `m` once the task has left its stack.
static NOINLINE void park(Task *t, pthread_mutex_t *m) { leave_task(t); runner()->unlock = m; switch_out(t, 0); switched_in(t); }

static void line_add(Line *l, Wait *w) { w->next = 0; w->prev = l->last; if (l->last) l->last->next = w; else l->first = w; l->last = w; w->queued = 1; }
static void line_first(Line *l, Wait *w) { w->prev = 0; w->next = l->first; if (l->first) l->first->prev = w; else l->last = w; l->first = w; w->queued = 1; }
// Behind those who came earlier. `turn` says when `w` came, and is 0 the first time. Whoever wakes up and finds that somebody else was faster keeps its turn.
static void line_in_turn(Line *l, Wait *w, int64_t *turn) {
  if (!*turn) { w->turn = *turn = ++l->turns; line_add(l, w); return; }
  Wait *next = l->first; w->turn = *turn; while (next && next->turn < w->turn) next = next->next;
  if (!next) { line_add(l, w); return; }
  w->next = next; w->prev = next->prev; if (next->prev) next->prev->next = w; else l->first = w; next->prev = w; w->queued = 1;
}
static void line_take(Line *l, Wait *w) {
  if (w->prev) w->prev->next = w->next; else l->first = w->next;
  if (w->next) w->next->prev = w->prev; else l->last = w->prev;
  w->queued = 0;
}
// All of these run under the lock that belongs to the line. Waiting gives it back and takes it again.
static void line_wait(Line *l, pthread_mutex_t *m) {
  Wait w = {0}; w.task = parkable(); line_add(l, &w);
  if (w.task) { park(w.task, m); pthread_mutex_lock(m); return; }
  pthread_cond_t c = PTHREAD_COND_INITIALIZER; w.cond = &c;
  block_begin(); while (w.queued) pthread_cond_wait(&c, m); block_end();
  pthread_cond_destroy(&c);
}
static void line_wake(Line *l) { Wait *w = l->first; if (!w) return; line_take(l, w); if (w->task) ready(w->task); else pthread_cond_signal(w->cond); }
static void line_wake_all(Line *l) { while (l->first) line_wake(l); }

// See `std.sched` below.
typedef struct Pool {
  pthread_mutex_t lock; pthread_cond_t wake; Task *first, *last; _Atomic int64_t told; _Atomic int sleeping; int closed, users, left;
  // Those that wait until no other task can go on, and those that wait until these cannot either. `outside` counts the tasks that wait for the
  // system, `away` the scopes in them whose tasks run elsewhere, and `handed` those that the scheduler has.
  pthread_mutex_t idle_lock; Line idle[2]; _Atomic int outside, away, handed;
} Pool;
static void count_out(Task *t, int n) { if (t && t->pool) t->pool->outside += n; }
static int elsewhere(Scope *s, Pool *p) { return p && (s->threads || s->pool != p); }

// ---- crashes: a wait that begins inside a catch is in its list, so that a crash there can end it

enum { H_OFF, H_SET, H_FIRING };
// `ended` belongs to the lock of the line, and `state` says whether somebody else may still touch this.
//
// If the program can be asked to stop, `cell` has the address of this as well: the one of the task, or `own`, and then this is in `alone`.
typedef struct Held {
  struct Held *next, *prev; Catch *in; pthread_mutex_t *lock; Line *line; Wait *wait; _Atomic int state; int ended, last;
  _Atomic(struct Held *) *cell, own; struct Held *after, *before;
} Held;
#define TAKEN ((Held *)1)
static pthread_mutex_t alone_lock = PTHREAD_MUTEX_INITIALIZER; static Held *alone;  // waits of threads that are no tasks
static pthread_mutex_t tree_lock = PTHREAD_MUTEX_INITIALIZER;  // for `kids` of all
static int is_over(Catch *c) { for (; c; c = c->outer) { if (c->crashed) return 1; if (c->shield) return 0; } return 0; }
static int must_end(Here *h) { return leavable(h) && (is_over(h->catch_) || (stopping > h->last_ && !h->quiet_)); }
static void alone_take(Held *h) {  // under `alone_lock`
  if (h->before) h->before->after = h->after; else alone = h->after;
  if (h->after) h->after->before = h->before;
}
// Under the lock of the line that `w` is in. Returns 1 if the wait must not begin. The caller gives the lock back then, and calls `unhold`.
static int hold_in(Held *h, Line *l, pthread_mutex_t *m, Wait *w, Catch *c, int quiet, int last) {
  *h = (Held){.lock = m, .line = l, .wait = w, .last = last};
  if (c) {
    pthread_mutex_lock(&c->lock); int over = is_over(c);
    if (!over) { h->in = c; h->state = H_SET; h->next = c->waits; if (c->waits) c->waits->prev = h; c->waits = h; }
    pthread_mutex_unlock(&c->lock); if (over) goto over;
  }
  if (stoppable && !quiet) {
    // Whoever sets `stopping` looks at all of these afterwards, so one of the two sees the other.
    if (w->task) { h->cell = &w->task->held; *h->cell = h; }
    else {
      h->cell = &h->own; h->own = h;
      pthread_mutex_lock(&alone_lock); h->after = alone; if (alone) alone->before = h; alone = h; pthread_mutex_unlock(&alone_lock);
    }
    if (stopping > last) goto over;
  }
  return 0;
over:
  h->ended = 1; if (w->queued) line_take(l, w);
  return 1;
}
static int hold(Held *h, Line *l, pthread_mutex_t *m, Wait *w) {
  Here *e = here(); if (leavable(e)) return hold_in(h, l, m, w, e->catch_, e->quiet_, e->last_);
  *h = (Held){0}; return 0;
}
// Not under the lock of the line. After this nobody touches `h` any more.
static void unhold(Held *h) {
  if (h->cell) {
    Held *me = h; int mine;
    if (h->cell == &h->own) {
      pthread_mutex_lock(&alone_lock); mine = atomic_compare_exchange_strong(h->cell, &me, 0); if (mine) alone_take(h); pthread_mutex_unlock(&alone_lock);
    } else mine = atomic_compare_exchange_strong(h->cell, &me, 0);
    if (!mine) while (*h->cell) sched_yield();
  }
  if (!h->in) return;
  pthread_mutex_lock(&h->in->lock);
  if (h->state == H_SET) { if (h->prev) h->prev->next = h->next; else h->in->waits = h->next; if (h->next) h->next->prev = h->prev; h->state = H_OFF; }
  pthread_mutex_unlock(&h->in->lock);
  while (h->state != H_OFF) sched_yield();
}
static void end_wait(Held *h) {
  pthread_mutex_t *m = h->lock; pthread_mutex_lock(m);
  if (h->wait->queued) { h->ended = 1; line_take(h->line, h->wait); if (h->wait->task) ready(h->wait->task); else pthread_cond_signal(h->wait->cond); }
  pthread_mutex_unlock(m);
}
static void end_waits(Catch *c) {  // under `tree_lock`
  for (;;) {
    pthread_mutex_lock(&c->lock); Held *h = c->waits;
    if (h) { c->waits = h->next; if (h->next) h->next->prev = 0; h->state = H_FIRING; }
    pthread_mutex_unlock(&c->lock); if (!h) break;
    end_wait(h); h->state = H_OFF;
  }
  for (Catch *k = c->kids; k; k = k->next) end_waits(k);
}
static void end_group(Catch *c) { if (c->shared) { pthread_mutex_lock(&tree_lock); end_waits(c); pthread_mutex_unlock(&tree_lock); } }
static void end_task(Task *t, int level) {
  Held *h = t->held; if (!h || h == TAKEN || !atomic_compare_exchange_strong(&t->held, &h, TAKEN)) return;
  if (h->last < level) { end_wait(h); t->held = 0; } else t->held = h;
}
static void end_descs(int level);
// Ends all waits in the program, and all that begin later, except those in cleanups. 1 leaves out those of `main`.
static void end_all(int level) {
  stopping = level; some_end = 1;
  for (int i = 0; i < level; i++) if (stop_fds[i][1] >= 0) { close(stop_fds[i][1]); stop_fds[i][1] = -1; }
  for (int i = 0;; i++) {
    pthread_mutex_lock(&stack_lock); char *m = i < chunk_count ? chunks[i] : 0; pthread_mutex_unlock(&stack_lock);
    if (!m) break;
    for (int k = 0; k < STACKS; k++) end_task(top_of(m + (size_t)k * STACK), level);
  }
  end_descs(level);
  for (;;) {
    pthread_mutex_lock(&alone_lock); Held *h = alone; while (h && h->last >= level) h = h->after;
    if (h) { alone_take(h); h->own = TAKEN; }
    pthread_mutex_unlock(&alone_lock); if (!h) break;
    end_wait(h); h->own = 0;
  }
}
// Like `line_wait`, but returns 1 if a crash or a stop ended the wait. The caller has put `w` into the line.
static int line_wait_as(Line *l, pthread_mutex_t *m, Wait *w) {
  Held h;
  pthread_cond_t c = PTHREAD_COND_INITIALIZER; w->task = parkable(); if (!w->task) w->cond = &c;
  if (hold(&h, l, m, w)) pthread_mutex_unlock(m);
  else if (w->task) park(w->task, m);
  else { block_begin(); while (w->queued) pthread_cond_wait(&c, m); block_end(); pthread_mutex_unlock(m); }
  unhold(&h); pthread_mutex_lock(m); return h.ended;
}
static int line_wait_turn(Line *l, pthread_mutex_t *m, int64_t *turn) { Wait w = {0}; line_in_turn(l, &w, turn); return line_wait_as(l, m, &w); }
static char *kept_text(const char *p, int64_t n) { char *c = malloc(n + 1); if (!c) die_oom(); memcpy(c, p, n); c[n] = 0; return c; }
static _Noreturn void crash(const char *pos, const char *msg, int64_t n) {
  if (here()->assuming_) { here()->assuming_ = 0; skipped = 1; }
  Catch *c = catch_of(here());
  pthread_mutex_lock(&c->lock);
  int first = !c->crashed; if (first) { c->msg = kept_text(msg, n); c->len = n; c->at = kept_text(pos, strlen(pos)); c->crashed = some_end = 1; }
  pthread_mutex_unlock(&c->lock);
  Hold *k = here()->held_; if (k && k->changes) { free(k->why); k->why = kept_text(pos, strlen(pos)); }
  if (first) end_group(c);
  raise_crash();
}
// What waits for a socket gives the socket back before it crashes.
static void end_here(void) { Here *h = here(); if (h->ended_) { h->ended_ = 0; if (leavable(h)) raise_crash(); } }

// ---- time limits

enum { T_OFF, T_SET, T_FIRING };
// With `desc` it belongs to a connection and stays set when a wait ends early, because the next one is near.
typedef struct Timer { struct Desc *desc; struct Heap *in; int64_t at, place; pthread_mutex_t *lock; Line *line; Wait *wait; _Atomic int state; int up; } Timer;
// There are 16 heaps, each with a lock of its own, so that tasks that wait at the same time do not wait for each other here.
static struct Heap { _Alignas(128) pthread_mutex_t lock; Timer **all; int64_t count, room; _Atomic int64_t next; } heaps[16] = {
#define H {PTHREAD_MUTEX_INITIALIZER, 0, 0, 0, INT64_MAX}
  H, H, H, H, H, H, H, H, H, H, H, H, H, H, H, H
#undef H
};
// No timer ends before this. Everybody reads it all the time, and it rarely changes.
static _Alignas(128) _Atomic int64_t no_timer = INT64_MAX;
static void timer_from(int64_t at) { int64_t k = no_timer; while (at < k && !atomic_compare_exchange_weak(&no_timer, &k, at)) {} }
static int64_t timer_next(void) {
  int64_t at = INT64_MAX;
  for (int i = 0; i < 16; i++) { int64_t k = heaps[i].next; if (k < at) at = k; }
  return at;
}
static void timer_put(struct Heap *h, Timer *t, int64_t i) { h->all[i] = t; t->place = i; }
static void timer_move(struct Heap *h, int64_t i) {
  Timer **all = h->all, *t = all[i];
  while (i && all[(i - 1) / 2]->at > t->at) { timer_put(h, all[(i - 1) / 2], i); i = (i - 1) / 2; }
  for (int64_t k; (k = 2 * i + 1) < h->count; i = k) {
    if (k + 1 < h->count && all[k + 1]->at < all[k]->at) k++;
    if (all[k]->at >= t->at) break;
    timer_put(h, all[k], i);
  }
  timer_put(h, t, i);
}
static void timer_first(struct Heap *h) { int64_t at = h->count ? h->all[0]->at : INT64_MAX; if (h->next != at) h->next = at; }
static void timer_take(struct Heap *h, Timer *t) {
  int64_t i = t->place; Timer *last = h->all[--h->count];
  if (last != t) { timer_put(h, last, i); timer_move(h, i); }
  timer_first(h);
}
static void timer_seen(int64_t at) {
  timer_from(at);
  if (at < poll_until) { pthread_mutex_lock(&idle_lock); if (polling && at < poll_until) poll_kick(polling->poll); pthread_mutex_unlock(&idle_lock); }
}
static void timer_set(Timer *t) {
  Runner *w = runner(); struct Heap *h = t->in = &heaps[w ? w->number & 15 : 0];
  pthread_mutex_lock(&h->lock);
  if (h->count == h->room) { h->room = h->room ? 2 * h->room : 64; h->all = realloc(h->all, h->room * sizeof *h->all); if (!h->all) die_oom(); }
  t->state = T_SET; timer_put(h, t, h->count++); timer_move(h, h->count - 1); timer_first(h);
  pthread_mutex_unlock(&h->lock); timer_seen(t->at);
}
// If it fires at this moment, whoever does that sees the new end.
static void timer_sooner(Timer *t, int64_t at) {
  struct Heap *h = t->in; pthread_mutex_lock(&h->lock);
  if (t->state == T_SET) { t->at = at; timer_move(h, t->place); timer_first(h); }
  pthread_mutex_unlock(&h->lock); timer_seen(at);
}
// After this nobody touches `t` any more.
static void timer_end(Timer *t) {
  struct Heap *h = t->in;
  if (t->state == T_SET) { pthread_mutex_lock(&h->lock); if (t->state == T_SET) { timer_take(h, t); t->state = T_OFF; } pthread_mutex_unlock(&h->lock); }
  while (t->state != T_OFF) sched_yield();
}
static void desc_time(struct Desc *d, int64_t now);
static void timers_run(void) {
  if (no_timer == INT64_MAX) return;
  int64_t now = rt_clock_mono(); if (no_timer > now) return;
  // Whoever is free first runs them. In the queue of one runner they would wait behind its long tasks.
  Runner *w = runner(); Queue up = {.lock = PTHREAD_MUTEX_INITIALIZER}; if (w) w->into = &up;
  for (struct Heap *h = heaps; h < heaps + 16; h++) while (h->next <= now) {
    pthread_mutex_lock(&h->lock);
    Timer *t = h->count && h->all[0]->at <= now ? h->all[0] : 0;
    if (t) { timer_take(h, t); t->state = T_FIRING; }
    pthread_mutex_unlock(&h->lock);
    if (!t) break;
    if (t->desc) { desc_time(t->desc, now); continue; }
    pthread_mutex_t *m = t->lock; pthread_mutex_lock(m);
    if (t->wait->queued) { t->up = 1; line_take(t->line, t->wait); ready(t->wait->task); }
    pthread_mutex_unlock(m); t->state = T_OFF;
  }
  if (w) { w->into = 0; if (up.count) { give(&up); wake_one(); } }
  no_timer = INT64_MAX; timer_from(timer_next());  // a timer that comes in between is seen by one of the two
}
// Like `line_wait` for a task, but not longer than until `end`. Returns 0 when the time is up, and 2 if a crash or a stop ended the wait.
static int line_wait_until(Task *me, Line *l, pthread_mutex_t *m, int64_t end) {
  Wait w = {0}; Timer t = {.at = end, .lock = m, .line = l, .wait = &w};
  w.task = me; line_add(l, &w); Held h;
  if (hold(&h, l, m, &w)) pthread_mutex_unlock(m);
  else {
    if (end != INT64_MAX) { count_out(me, 1); timer_set(&t); }
    park(me, m);
    if (end != INT64_MAX) { timer_end(&t); count_out(me, -1); }
  }
  unhold(&h); pthread_mutex_lock(m);
  return h.ended ? 2 : !t.up;
}
static int task_sleep(int64_t ns) {
  Task *me = parkable(); if (!me) return 0;
  pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; Line l = {0}; int64_t now = rt_clock_mono();
  pthread_mutex_lock(&m); int r = line_wait_until(me, &l, &m, ns > INT64_MAX - 1 - now ? INT64_MAX - 1 : now + ns); pthread_mutex_unlock(&m);
  if (r == 2) raise_crash();
  return 1;
}

// ---- sockets: a task waits until the system says that something changed

// These are never given back, only used again, so that a late event finds one. At worst it makes somebody try once more.
typedef struct Desc {
  pthread_mutex_t lock; Line line[2]; int ready[2]; int added; _Atomic int closed; Poll *poll; struct Desc *next, *all;
  _Atomic int over, dry;  // the other side sends nothing more; and the last read took all there was, so the next one has to wait first
  // Whoever waits for reading, and until when. `late` says that the time was up. `timer` fires at that time or before it.
  Wait *_Atomic reader; int64_t until; int late; Timer timer;
  // While a task waits without a stack, see `rt_net_again`, this stands for it. It has no `sp`.
  Task stub; Wait wait; Held held;
} Desc;
static pthread_mutex_t desc_lock = PTHREAD_MUTEX_INITIALIZER; static Desc *descs, *all_descs;
static Desc *desc_new(void) {
  pthread_mutex_lock(&desc_lock);
  Desc *d = descs; if (d) descs = d->next;
  pthread_mutex_unlock(&desc_lock);
  if (!d) {
    d = calloc(1, sizeof *d); if (!d) die_oom();
    pthread_mutex_init(&d->lock, 0); d->timer.desc = d; pthread_mutex_lock(&desc_lock); d->all = all_descs; all_descs = d; pthread_mutex_unlock(&desc_lock);
  }
  pthread_mutex_lock(&d->lock); d->ready[0] = d->ready[1] = d->added = d->closed = d->over = d->dry = 0; d->reader = 0; pthread_mutex_unlock(&d->lock);
  return d;
}
static void desc_free(Desc *d) {
  if (!d) return;
  if (d->added) { d->poll->count--; desc_count--; }
  pthread_mutex_lock(&desc_lock); d->next = descs; descs = d; pthread_mutex_unlock(&desc_lock);
}
static void end_descs(int level) {
  pthread_mutex_lock(&desc_lock); Desc *d = all_descs; pthread_mutex_unlock(&desc_lock);
  for (; d; d = d->all) end_task(&d->stub, level);
}
static void desc_event(Desc *d, int out, int over) {
  pthread_mutex_lock(&d->lock); if (over) d->over = 1;
  if (d->line[out].first) line_wake_all(&d->line[out]); else d->ready[out] = 1;
  pthread_mutex_unlock(&d->lock);
}
static void desc_close(Desc *d) {
  if (!d) return;
  pthread_mutex_lock(&d->lock); d->closed = 1; line_wake_all(&d->line[0]); line_wake_all(&d->line[1]); pthread_mutex_unlock(&d->lock);
}
#ifdef __APPLE__
static int poll_open(Poll *p) {
  struct kevent e; EV_SET(&e, 0, EVFILT_USER, EV_ADD | EV_CLEAR, 0, 0, 0);
  if ((p->fd = kqueue()) < 0) return 0;
  fcntl(p->fd, F_SETFD, FD_CLOEXEC); return !kevent(p->fd, &e, 1, 0, 0, 0);
}
static void poll_kick(Poll *p) { struct kevent e; EV_SET(&e, 0, EVFILT_USER, 0, NOTE_TRIGGER, 0, 0); kevent(p->fd, &e, 1, 0, 0, 0); }
static int poll_add(Poll *p, int fd, Desc *d) {
  struct kevent e[2]; EV_SET(&e[0], fd, EVFILT_READ, EV_ADD | EV_CLEAR, 0, 0, d); EV_SET(&e[1], fd, EVFILT_WRITE, EV_ADD | EV_CLEAR, 0, 0, d);
  return kevent(p->fd, e, 2, 0, 0, 0);
}
static void poll_look(int fd, int64_t ns) {
  struct kevent e[128]; struct timespec t = {ns / 1000000000, ns % 1000000000};
  int n = kevent(fd, 0, 0, e, 128, ns < 0 ? 0 : &t);
  for (int i = 0; i < n; i++) if (e[i].udata) desc_event(e[i].udata, e[i].filter == EVFILT_WRITE, e[i].flags & EV_EOF);
}
#else
static int poll_open(Poll *p) {
  p->fd = epoll_create1(EPOLL_CLOEXEC); p->kick = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
  struct epoll_event e = {EPOLLIN | EPOLLET, {0}}; if (p->fd >= 0 && p->kick >= 0 && !epoll_ctl(p->fd, EPOLL_CTL_ADD, p->kick, &e)) return 1;
  if (p->fd >= 0) close(p->fd);
  if (p->kick >= 0) close(p->kick);
  return 0;
}
static void poll_kick(Poll *p) { uint64_t one = 1; if (write(p->kick, &one, 8) < 0) {} }
static int poll_add(Poll *p, int fd, Desc *d) { struct epoll_event e = {EPOLLIN | EPOLLOUT | EPOLLRDHUP | EPOLLET, {d}}; return epoll_ctl(p->fd, EPOLL_CTL_ADD, fd, &e); }
static void poll_look(int fd, int64_t ns) {
  struct epoll_event e[128]; int n = -1;
  if (ns > 0) { struct timespec t = {ns / 1000000000, ns % 1000000000}; n = syscall(441, fd, e, 128, &t, 0, 0); }  // epoll_pwait2
  if (ns <= 0 || (n < 0 && errno != EINTR)) n = epoll_wait(fd, e, 128, ns < 0 ? -1 : ns > 1000000000000 ? 1000000 : (int)((ns + 999999) / 1000000));
  for (int i = 0; i < n; i++) if (e[i].data.ptr) {
    if (e[i].events & (EPOLLIN | EPOLLRDHUP | EPOLLHUP | EPOLLERR)) desc_event(e[i].data.ptr, 0, e[i].events & (EPOLLRDHUP | EPOLLHUP | EPOLLERR));
    if (e[i].events & (EPOLLOUT | EPOLLHUP | EPOLLERR)) desc_event(e[i].data.ptr, 1, 0);
  }
}
#endif
// Under `idle_lock`: a new one, or none if there are enough or the system has no more
static Poll *poll_new(void) {
  void *m; if (poll_count >= cores || posix_memalign(&m, 128, sizeof(Poll))) return 0;
  Poll *p = memset(m, 0, sizeof(Poll)); if (!poll_open(p)) { free(p); return 0; }
  pthread_mutex_init(&p->q.lock, 0); polls[poll_count] = p; poll_count++; return p;
}
// The one that a socket goes to for good: that of the runner here, unless it has clearly more than another
static Poll *poll_for(void) {
  if (poll_count < cores && desc_count >= poll_count) {
    pthread_mutex_lock(&idle_lock); Poll *p = poll_new(); if (p) poll_leave(p);
    pthread_mutex_unlock(&idle_lock);
  }
  Runner *w = runner(); Poll *own = w ? w->poll : 0, *best = 0; int least = INT32_MAX;
  for (int i = 0, n = poll_count; i < n; i++) { int k = polls[i]->count; if (k < least) { least = k; best = polls[i]; } }
  return own && own->count <= least + least / 16 + 2 ? own : best;
}
// For a socket that will get another one of these
static void desc_gone(int fd, Desc *d) {
#ifdef __APPLE__
  if (d->added) { struct kevent e[2]; EV_SET(&e[0], fd, EVFILT_READ, EV_DELETE, 0, 0, 0); EV_SET(&e[1], fd, EVFILT_WRITE, EV_DELETE, 0, 0, 0); kevent(d->poll->fd, &e[0], 1, 0, 0, 0); kevent(d->poll->fd, &e[1], 1, 0, 0, 0); }
#else
  if (d->added) epoll_ctl(d->poll->fd, EPOLL_CTL_DEL, fd, &(struct epoll_event){0});
#endif
  desc_free(d);
}
static int desc_added(Desc *d, int fd) {
  if (d->added) return 1;
  Poll *p = poll_for(); if (!p) return 0;
  d->poll = p; d->added = 1; p->count++; desc_count++;
  if (poll_add(p, fd, d)) { d->added = 0; p->count--; desc_count--; return 0; }
  return 1;
}
// Under the lock: `w` waits for reading until `end`.
static void desc_until(Desc *d, Wait *w, int64_t end) {
  d->reader = w; d->until = end; d->late = 0; if (end == INT64_MAX) return;
  Timer *t = &d->timer;
  if (t->state == T_OFF) { t->at = end; timer_set(t); } else if (end < t->at) timer_sooner(t, end);
}
static void desc_time(Desc *d, int64_t now) {
  pthread_mutex_lock(&d->lock); Wait *w = d->reader; d->timer.state = T_OFF;
  if (w && w->queued) {
    if (d->until <= now) { d->late = 1; line_take(&d->line[0], w); ready(w->task); }
    else if (d->until != INT64_MAX) { d->timer.at = d->until; timer_set(&d->timer); }
  }
  pthread_mutex_unlock(&d->lock);
}
// Like `line_wait_until`
static int desc_wait(Task *me, Desc *d, int64_t end) {
  Wait w = {0}; Held h; int late = 0; w.task = me; line_add(&d->line[0], &w);
  if (hold(&h, &d->line[0], &d->lock, &w)) { pthread_mutex_unlock(&d->lock); unhold(&h); pthread_mutex_lock(&d->lock); }
  else { desc_until(d, &w, end); count_out(me, 1); park(me, &d->lock); count_out(me, -1); unhold(&h); pthread_mutex_lock(&d->lock); late = d->late; d->reader = 0; }
  return h.ended ? 2 : !late;
}
// Waits until reading (or, with `out`, writing) may work. 1: try again. 0: the time is up. -1: closed. -2: this is no task, so the thread has to wait.
static int task_wait_fd(int fd, Desc *d, int out, int64_t end) {
  Task *me = parkable(); if (!me || !d) return -2;
  int r = 1;
  pthread_mutex_lock(&d->lock);
  if (!desc_added(d, fd)) { pthread_mutex_unlock(&d->lock); return -2; }
  if (d->closed) r = -1;
  else if (d->ready[out]) d->ready[out] = 0;
  else { r = out || d->reader ? line_wait_until(me, &d->line[out], &d->lock, end) : desc_wait(me, d, end); if (r == 2) here()->ended_ = 1; if (d->closed || r == 2) r = -1; }
  pthread_mutex_unlock(&d->lock);
  return r;
}

// ---- a task that begins again: between two requests, a connection of a server needs no stack

// Only `std.http` calls these two. This task has the connection, which gets closed if the task has to end early. Returns 0 the first time, then 1 if
// there is something to read, or it is worth a try, and 2 if the time limit of the connection was over.
// With a negative number, the next task that this one spawns gets the connection, also if it has to end before it begins.
int64_t rt_net_task(int64_t id) { Task *t = parkable(); if (!t) return 0; if (id < 0) { t->gives = -id; return 0; } t->conn = id; return t->why; }
static int again_ready(Task *t);
// After its function returned, this task begins again with the same one, as soon as there is something to read. Returns 0 where that does not work.
int64_t rt_net_again(void) { Task *t = parkable(); return t && !t->pool && again_ready(t); }
// With a frame of its own, because `task_main` never returns. Under the lock of its `desc`: puts what is left of the task into the line there. Returns 0 if it has to go on now, and -1 if it has to end.
static NOINLINE int again_wait(Task *t) {
  Desc *d = t->desc; char c; d->dry = 0;  // it begins again when there is something
  if (!desc_added(d, t->fd) || d->closed || d->over) return 0;
  // An event may be older than the last read.
  if (d->ready[0]) { d->ready[0] = 0; if (recv(t->fd, &c, 1, MSG_PEEK | MSG_DONTWAIT) >= 0 || (errno != EAGAIN && errno != EWOULDBLOCK)) return 0; }
  Task *s = &d->stub; s->in = t->in; s->run = t->run; s->f = t->f; s->quiet = t->quiet; s->last = t->last; s->conn = t->conn; s->fd = t->fd; s->limit = t->limit; s->held = 0;
  d->wait = (Wait){.task = s}; line_add(&d->line[0], &d->wait);
  Catch *k = t->in->in; if (!k && !stoppable) d->held = (Held){0}; else if (hold_in(&d->held, &d->line[0], &d->lock, &d->wait, k, t->quiet, t->last)) return -1;
  desc_until(d, &d->wait, t->limit > 0 ? rt_clock_mono() + t->limit : INT64_MAX); return 1;
}
static void task_main(Task *t);
static Task *stub_task(Task *s) {
  Task *t = stack_new(); char *low = t->low; memset(t, 0, sizeof *t); t->low = low;
  t->in = s->in; t->run = s->run; t->f = s->f; t->quiet = s->quiet; t->last = s->last; t->conn = s->conn; t->fd = s->fd; t->limit = s->limit; t->desc = (Desc *)((char *)s - offsetof(Desc, stub));
  t->sp = first_frame((char *)t, t, task_main, rt_task_entry); return t;
}

// ---- runners

// Looks for news of its sockets, for up to `ns`.
static void look_own(Runner *w, int64_t ns) {
  Poll *p = w->poll; if (!p) return;
  int64_t now = 0;
  if (p->ran) { now = rt_clock_mono(); int64_t one = (now - p->looked) / p->ran; p->pace += ((one > 1000000 ? 1000000 : one) - p->pace) / 4; p->ran = 0; }
  w->into = &p->q; poll_look(p->fd, ns); w->into = 0;
  int64_t n = p->q.count; if (!n) { if (p->share) p->share = 0; return; }
  p->looked = now && !ns ? now : rt_clock_mono();
  // With work for more than 100 microseconds, others may help.
  int much = n > 1 && n * p->pace > 100000; if (p->share != much) p->share = much;
  if (much) wake_one();
}
static Task *pop_own(Runner *w) { Poll *p = w->poll; Task *t = p ? pop(&p->q) : 0; if (t) p->ran++; return t; }
// Sleeps until there may be work.
static void rest(Runner *w) {
  // With one runner too many there may still be tasks here. At full load nobody looks for them, and they would wait until this one wakes up.
  Poll *p = w->poll; if (p) give(&p->q);
  give(&w->q);
  pthread_mutex_lock(&idle_lock);
  resting++; active--;
  if (any_ready() && active < cores) { resting--; active++; pthread_mutex_unlock(&idle_lock); return; }
  w->woken = 0;
  if (!p) { if ((p = poll_free)) poll_free = p->next; else p = poll_new(); w->poll = p; }
  if (!p) {
    w->asleep = asleep; asleep = w; while (!w->woken) pthread_cond_wait(&w->wake, &idle_lock);
    pthread_mutex_unlock(&idle_lock); return;
  }
  w->asleep = near; near = w; int64_t until = INT64_MAX, k; int first = !polling;
  if (first) { polling = w; until = timer_next(); poll_until = until; if ((k = timer_next()) < until) until = k; }  // a timer that came between is seen here or sees `poll_until`
  pthread_mutex_unlock(&idle_lock);
  int64_t now = until == INT64_MAX ? 0 : rt_clock_mono();
  look_own(w, until == INT64_MAX ? -1 : until > now ? until - now : 0);
  pthread_mutex_lock(&idle_lock);
  if (first) { polling = 0; poll_until = 0; }  // while somebody works, the watcher looks at the clock
  if (!w->woken) { Runner **at = &near; while (*at != w) at = &(*at)->asleep; *at = w->asleep; resting--; active++; watcher_wake(); }
  pthread_mutex_unlock(&idle_lock);
  timers_run();
}
static Task *next_task(Runner *w) {
  for (;;) {
    // From time to time in another order, so that nobody waits forever. Not only every 128 turns, because 128 long ones can take most of a second.
    int room = active <= cores; Task *t;
    if (w->turn % 128 == 0 || w->look) { w->look = 0; timers_run(); look_own(w, 0); if ((t = take_share(w)) || (room && ((t = pop_own(w)) || (t = pop(&w->q))))) return t; }
    if (w->ahead && room) { w->ahead--; if ((t = pop(&w->q))) return t; }
    t = take_soon(w);
    if (t && !room) { push(&w->q, t, t, 1); t = 0; }
    if (t || (room && ((t = pop(&w->q)) || (t = pop_own(w))))) return t;
    if (room) {
      timers_run(); look_own(w, 0);
      if ((t = pop_own(w)) || (t = pop(&w->q)) || (t = steal(&outside, 1, &w->q))) { if (w->q.count) wake_one(); return t; }
      if (2 * looking < cores) {
        looking++;
        for (int64_t end = rt_clock_mono() + 30000; !t && rt_clock_mono() < end;) {
          t = look_around(w); if (!t && w->poll) { look_own(w, 0); t = pop_own(w); }
          for (int i = 0; i < 32 && !t; i++) relax();
        }
        // Whoever makes a task ready from here on sees that nobody looks. What was ready before is found now.
        --looking; if (!t) t = steal_late();
        if (t) { if (vain) vain = 0; } else vain++;
        if (!looking && t && any_ready()) wake_one();
      }
      if (t) return t;
    }
    rest(w);
  }
}
// For runtime/profile.c: a thread begins or ends, and the upper end of the stack with `sp` if a task runs there. `w` is what `runner_` of that
// thread points to, which is in the middle of anything.
void (*rt_thread_begins)(void), (*rt_thread_ends)(void);
void *rt_runner(void) { return &here()->runner_; }
uintptr_t rt_task_top(void *w, uintptr_t sp) {
  Runner *r = *(Runner **)w; Task *t = r ? r->now : 0;
  return t && sp > (uintptr_t)t->low && sp < (uintptr_t)t ? (uintptr_t)t : 0;
}
static void slot_free(int64_t id);
static NOINLINE void run_task(Runner *w, Task *t) {
  if (!t->sp) t = stub_task(t);
  w->now = t; w->turn++;
#ifdef FIBER_ASAN
  __sanitizer_start_switch_fiber(&w->fake, t->low, STACK);
#endif
  rt_switch(&w->sp, t->sp);
#ifdef FIBER_ASAN
  __sanitizer_finish_switch_fiber(w->fake, 0, 0);
#endif
  w->turn++; w->now = 0;
  if (w->again) { t = w->again; w->again = 0; ready(t); }
  if (w->unlock) { pthread_mutex_t *m = w->unlock; w->unlock = 0; pthread_mutex_unlock(m); }
  if (w->dead) { t = w->dead; w->dead = 0; if (t->pool) slot_free(t->id); stack_free(t); }
  if (w->stuck) unstick(w);
}
static void *runner_main(void *p) {
  Runner *w = p; here()->runner_ = w; if (rt_thread_begins) rt_thread_begins();
  for (;;) run_task(w, next_task(w));
  return 0;
}
static void tasks_start(void) {
  page = sysconf(_SC_PAGESIZE); cores = 0;
#ifdef __linux__
  cpu_set_t set; if (!sched_getaffinity(0, sizeof set, &set)) cores = CPU_COUNT(&set);
#endif
  if (cores < 1) cores = sysconf(_SC_NPROCESSORS_ONLN);
  if (cores < 1) cores = 1;
  if (cores > CPU_MOST) cores = CPU_MOST;
  sleep_in_task = task_sleep;
  pthread_attr_t a; pthread_t th; pthread_attr_init(&a); pthread_attr_setdetachstate(&a, PTHREAD_CREATE_DETACHED); pthread_attr_setstacksize(&a, 1 << 17);
  watcher_rests = 1;
  if (pthread_create(&th, &a, watch, 0)) { fputs("cannot start a task\n", stderr); exit(1); }
  pthread_attr_destroy(&a);
}

// ---- sockets
// Open files are here, too. A program holds numbers, which are never used twice, so an old one cannot reach a socket that was opened later.

enum { CONN, LISTENER, FILE_, UDP };
// What `tls.c` does for an encrypted connection, in place of `recv` and `send`. The functions that can fail return -1 and call `rt_net_failed`.
typedef struct { ssize_t (*read)(void *, char *, size_t); int (*write)(void *, const char *, size_t); void (*finish)(void *), (*stop)(void *), (*end)(void *); const char *(*peer)(void *); } Tls;
typedef struct { int64_t id; int fd, wake[2], users; signed char kind; char closing; void *tls; const Tls *how; Desc *desc; int64_t ns; } Sock;
// There are 16 tables, each with a lock of its own, so that tasks do not wait for each other: a task puts all it opens into one of them.
// The lowest 4 bits of a number say which table, the next 28 the place in it, and the upper half counts how often that place was used. Free
// places have the kind -1 and hold the next free one in `users`.
static struct Socks { _Alignas(128) pthread_mutex_t lock; Sock *all; int64_t n, cap; int free; } socks[16] = {
#define S {PTHREAD_MUTEX_INITIALIZER, 0, 0, 0, -1}
  S, S, S, S, S, S, S, S, S, S, S, S, S, S, S, S
#undef S
};
static struct Socks *sock_lock(int64_t id) { struct Socks *t = &socks[id & 15]; pthread_mutex_lock(&t->lock); return t; }
static Sock *sock_at(struct Socks *t, int64_t id) { int64_t i = (id & 0xffffffff) >> 4; return i < t->n && t->all[i].id == id && t->all[i].kind >= 0 ? &t->all[i] : 0; }
static NOINLINE int64_t sock_add(int fd, int *wake, char kind) {
  Desc *desc = kind == FILE_ ? 0 : desc_new();
  static _Atomic int threads; Here *h = here();
  if (!h->table_) h->table_ = (threads++ & 15) + 1;
  int mine = h->table_ - 1;
  struct Socks *t = sock_lock(mine);
  int64_t i = t->free, id;
  if (i >= 0) { t->free = t->all[i].users; id = t->all[i].id + (1LL << 32); }
  else {
    if (t->n == t->cap) { t->cap = t->cap ? t->cap * 2 : 16; t->all = realloc(t->all, t->cap * sizeof *t->all); if (!t->all) die_oom(); }
    i = t->n++; id = i << 4 | mine | 1LL << 32;
  }
  t->all[i] = (Sock){.id = id, .fd = fd, .wake = {wake ? wake[0] : -1, wake ? wake[1] : -1}, .kind = kind, .desc = desc};
  pthread_mutex_unlock(&t->lock);
  return id;
}
// The task that runs here, if it is the one of this connection and holds its socket from one request to the next. That saves it the lock of
// the table each time. Others can still close the socket: then `desc` says so, and it goes away when the task gives it back.
static NOINLINE Task *keeper(int64_t id) { Runner *w = runner(); Task *t = w ? w->now : 0; return t && t->keeps && t->conn == id ? t : 0; }
// Returns a copy that stays usable until `sock_put`, or one with `fd` -1.
static NOINLINE Sock sock_get(int64_t id, char kind) {
  Task *of = kind == CONN ? keeper(id) : 0;
  if (of) return (Sock){.id = id, .fd = of->desc->closed ? -1 : of->fd, .kind = CONN, .wake = {-1, -1}, .desc = of->desc, .ns = of->limit};
  Sock r = {0}; r.fd = -1;
  struct Socks *t = sock_lock(id);
  Sock *s = sock_at(t, id);
  if (s && s->kind == kind && !s->closing) { s->users++; r = *s; }
  pthread_mutex_unlock(&t->lock);
  return r;
}
// Takes it out of the table. The caller closes the copy after it gave back the lock, because that can take a while.
static Sock sock_take(struct Socks *t, Sock *s) { Sock r = *s; s->kind = -1; s->users = t->free; t->free = s - t->all; return r; }
// What arrives is read into a buffer that belongs to the thread and is copied from there. A task must not keep it while it waits, so that
// a connection that waits has no buffer.
enum { IO_ROOM = 1 << 16 };
static char *io_room(void) { if (!io && !(io = malloc(IO_ROOM))) die_oom(); return io; }
static void sock_close(Sock s) {
  if (s.fd < 0) return;
  if (s.tls) s.how->end(s.tls);
  if (s.wake[0] >= 0) { close(s.wake[0]); close(s.wake[1]); }
  else if (s.kind == CONN) {
    // Closing with unread input would reset the connection, and the other side could lose the last answer.
    char *b = io_room(); shutdown(s.fd, SHUT_WR);
    for (int i = 0; i < 16 && recv(s.fd, b, IO_ROOM, MSG_DONTWAIT) > 0; i++) {}
  }
  close(s.fd); desc_free(s.desc);
}
static NOINLINE void sock_put(int64_t id) {
  if (keeper(id)) { end_here(); return; }
  int e = errno; Sock old = {0}; old.fd = -1;
  struct Socks *t = sock_lock(id);
  Sock *s = sock_at(t, id);
  if (!--s->users && s->closing) old = sock_take(t, s);
  pthread_mutex_unlock(&t->lock);
  sock_close(old);
  errno = e; end_here();
}
void rt_net_close(int64_t id, int64_t kind) {
  Task *of = kind == CONN ? keeper(id) : 0; if (of) { of->keeps = of->again = 0; sock_put(id); }
  Sock old = {0}; old.fd = -1;
  struct Socks *t = sock_lock(id);
  Sock *s = sock_at(t, id);
  if (s && s->kind == kind && !s->closing) {
    s->closing = 1; if (s->users) desc_close(s->desc);
    if (!s->users) old = sock_take(t, s);
    else if (s->wake[1] >= 0) { if (write(s->wake[1], "", 1) < 0) {} }
    else if (kind == CONN) { if (s->tls) s->how->stop(s->tls); shutdown(s->fd, SHUT_RDWR); }
  }
  pthread_mutex_unlock(&t->lock);
  sock_close(old);
}
// Waits until reading (or, with `out`, writing) may work. 0 when the time is up, -1 when the socket was closed. `end` is 0 for no limit.
static int sock_wait(int fd, int wake, Desc *d, int out, int64_t end) {
  int r = task_wait_fd(fd, d, out, end ? end : INT64_MAX);
  if (r != -2) return r;
  struct pollfd p[3] = {{fd, out ? POLLOUT : POLLIN, 0}, {wake, POLLIN, 0}, {stop_fd(), POLLIN, 0}};
  block_begin();
  for (;;) {
    int64_t left = end ? (end - rt_clock_mono() + 999999) / 1000000 : -1;
    Here *h = here(); int near = leavable(h) && h->catch_ && h->catch_->shared;
    if (must_end(h)) { h->ended_ = 1; r = -1; break; }
    int most = near ? SLICE / 1000000 : 1000000000, k = poll(p, 3, !end ? (near ? most : -1) : left < 0 ? 0 : left > most ? most : (int)left);
    if (k < 0 && errno == EINTR) continue;
    if (!k && near && (!end || left > most)) continue;
    if (!k && left > 1000000000) continue;
    if (k > 0 && p[2].revents) continue;
    r = k > 0 && p[1].revents ? -1 : k ? 1 : 0; break;
  }
  block_end(); return r;
}
static void sock_block(int fd, int on) { int f = fcntl(fd, F_GETFL); fcntl(fd, F_SETFL, on ? f & ~O_NONBLOCK : f | O_NONBLOCK); }
// Settings for a connection
static void sock_ready(int fd) {
  int one = 1;
  sock_block(fd, 1);
  fcntl(fd, F_SETFD, FD_CLOEXEC);
  setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
#ifdef SO_NOSIGPIPE
  setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
#endif
}
static struct addrinfo *resolve(Str *host, int64_t port, int flags) {
  if (port < 0 || port > 65535) { fail_with(EINVAL, "a port is a number from 0 to 65535"); return 0; }
  if (!host->n || memchr(host->p, 0, host->n)) { fail_with(EINVAL, "not a host name"); return 0; }
  struct addrinfo want = {0}, *r = 0; char p[8], *h = cstr(host);
  want.ai_socktype = SOCK_STREAM; want.ai_flags = flags; snprintf(p, sizeof p, "%d", (int)port);
  block_begin(); int e = getaddrinfo(h, p, &want, &r); block_end(); free(h);
  if (e) { fail_with(e == EAI_SYSTEM && errno ? errno : e == EAI_NONAME ? ENOENT : EIO, e == EAI_SYSTEM ? 0 : gai_strerror(e)); return 0; }
  return r;
}
// How long each wait for the other side may take
static int64_t sock_limit(int64_t id, int64_t ns) {
  struct Socks *t = sock_lock(id); Sock *s = sock_at(t, id); if (s) s->ns = ns;
  Task *of = keeper(id); if (of) of->limit = ns;
  pthread_mutex_unlock(&t->lock); return id;
}
static int64_t sock_end(Sock *s) { return s->ns > 0 ? rt_clock_mono() + s->ns : 0; }
// An open socket, or -1
int rt_net_dial(Str *host, int64_t port, int64_t ns) {
  last_errno = 0; last_msg = 0;
  struct addrinfo *all = resolve(host, port, 0);
  if (!all) return -1;
  int64_t end = rt_clock_mono() + ns; int fd = -1;
  for (struct addrinfo *a = all; a && fd < 0; a = a->ai_next) {
    fd = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
    if (fd < 0) { last_errno = errno; continue; }
    sock_block(fd, 0);
    int e = connect(fd, a->ai_addr, a->ai_addrlen) ? errno : 0;
    if (e == EINPROGRESS || e == EINTR) {
      Desc *d = desc_new();
      for (;;) {
        int n = sock_wait(fd, -1, d, 1, ns > 0 ? end : 0); socklen_t k = sizeof e;
        if (n == 0) e = ETIMEDOUT; else if (n < 0) e = ECANCELED; else getsockopt(fd, SOL_SOCKET, SO_ERROR, &e, &k);
        // A late event for the socket that had `d` before says nothing about this one.
        struct sockaddr_storage to; socklen_t m = sizeof to;
        if (e || !getpeername(fd, (struct sockaddr *)&to, &m) || errno != ENOTCONN) break;
      }
      desc_gone(fd, d);
    }
    if (e) { close(fd); fd = -1; last_errno = e; continue; }
    sock_ready(fd); last_errno = 0;
  }
  freeaddrinfo(all);
  return fd;
}
int64_t rt_net_connect(Str *host, int64_t port, int64_t ns) { int fd = rt_net_dial(host, port, ns); if (fd < 0) { end_here(); return 0; } return sock_limit(sock_add(fd, 0, CONN), ns); }
// For `tls.c`
void *rt_net_desc(void) { return desc_new(); }
void rt_net_undesc(void *d) { desc_free(d); }
// 0 also if the task has to end. Its caller gives up then, and `end_here` does the rest.
int rt_net_wait(int fd, void *d, int out, int64_t end) { int r = sock_wait(fd, -1, d, out, end); return here()->ended_ ? 0 : r; }
// A lock that somebody may hold while they wait
typedef struct { pthread_mutex_t lock; Line line; int taken; } Gate;
void *rt_gate_new(void) { Gate *g = calloc(1, sizeof *g); if (!g) die_oom(); pthread_mutex_init(&g->lock, 0); return g; }
void rt_gate_enter(void *p) { Gate *g = p; pthread_mutex_lock(&g->lock); while (g->taken) line_wait(&g->line, &g->lock); g->taken = 1; pthread_mutex_unlock(&g->lock); }
void rt_gate_leave(void *p) { Gate *g = p; pthread_mutex_lock(&g->lock); g->taken = 0; line_wake(&g->line); pthread_mutex_unlock(&g->lock); }
void rt_gate_free(void *p) { Gate *g = p; pthread_mutex_destroy(&g->lock); free(g); }
// Waits for `rt_line_wake`, under a lock and not longer than until `end`, or 0 for no limit
void *rt_line_new(void) { Line *l = calloc(1, sizeof *l); if (!l) die_oom(); return l; }
void rt_line_free(void *l) { free(l); }
void rt_line_wake(void *l) { line_wake_all(l); }
void rt_line_wait(void *line, pthread_mutex_t *m, int64_t end) {
  Line *l = line; Task *me = parkable();
  if (!end) { line_wait(l, m); return; }
  if (me) { line_wait_until(me, l, m, end); return; }
  Wait w = {0}; pthread_cond_t c = PTHREAD_COND_INITIALIZER; w.cond = &c; line_add(l, &w);
  int64_t left = end - rt_clock_mono(), at = rt_clock_now() + left;
  block_begin(); while (w.queued && !pthread_cond_timedwait(&c, m, &(struct timespec){at / 1000000000, at % 1000000000})) {} block_end();
  if (w.queued) line_take(l, &w);
  pthread_cond_destroy(&c);
}
void rt_block(int on) { int e = errno; if (on) block_begin(); else block_end(); errno = e; }
void rt_net_failed(int e, const char *msg) { fail_with(e, msg); }
// `d` belongs to the socket from here on.
int64_t rt_net_add(int fd, const Tls *how, void *tls, void *d) {
  int64_t id = sock_add(fd, 0, CONN);
  struct Socks *t = sock_lock(id); Sock *s = sock_at(t, id); s->tls = tls; s->how = how; if (d) { desc_free(s->desc); s->desc = d; }
  pthread_mutex_unlock(&t->lock); return id;
}
int64_t rt_net_listen(Str *host, int64_t port) {
  last_errno = 0; last_msg = 0;
  struct addrinfo *all = resolve(host, port, AI_PASSIVE);
  if (!all) return 0;
  int64_t id = 0;
  for (struct addrinfo *a = all; a && !id; a = a->ai_next) {
    int fd = socket(a->ai_family, a->ai_socktype, a->ai_protocol), one = 1, wake[2];
    if (fd < 0) { last_errno = errno; continue; }
    fcntl(fd, F_SETFD, FD_CLOEXEC); setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one); setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    if (bind(fd, a->ai_addr, a->ai_addrlen) || listen(fd, 4096) || pipe(wake)) { last_errno = errno; close(fd); continue; }
    fcntl(wake[0], F_SETFD, FD_CLOEXEC); fcntl(wake[1], F_SETFD, FD_CLOEXEC);
    sock_block(fd, 0); last_errno = 0; id = sock_add(fd, wake, LISTENER);
  }
  freeaddrinfo(all);
  return id;
}
// 0 when the listener was closed.
int64_t rt_net_accept(int64_t id, int64_t ns) {
  may_end_now();
  last_errno = 0; last_msg = 0;
  Sock s = sock_get(id, LISTENER);
  if (s.fd < 0) return 0;
  int64_t r = 0;
  for (;;) {
#ifdef __linux__
    int fd = accept4(s.fd, 0, 0, SOCK_CLOEXEC);  // it has TCP_NODELAY from the listener
#else
    int fd = accept(s.fd, 0, 0);
    if (fd >= 0) sock_ready(fd);
#endif
    // Each connection goes into another table, because the tasks that use them run at the same time.
    if (fd >= 0) { here()->table_ = here()->table_ % 16 + 1; r = sock_limit(sock_add(fd, 0, CONN), ns); break; }
    if (errno == EAGAIN || errno == EWOULDBLOCK) {
      if (sock_wait(s.fd, s.wake[0], s.desc, 0, 0) < 0) break;
      continue;
    }
    // The other side gave up, or the system is short of something that other connections will give back.
    if (errno == EMFILE || errno == ENFILE || errno == ENOBUFS || errno == ENOMEM) rt_clock_sleep(20000000);
    else if (errno == EBADF || errno == EINVAL || errno == ENOTSOCK || errno == EOPNOTSUPP) { last_errno = errno; break; }
  }
  sock_put(id);
  return r;
}
// After `recv` or `send` with MSG_DONTWAIT failed: whether to try again
static int sock_again(Sock *s, int out, int64_t *end) {
  if (errno == EINTR) return 1;
  if (errno != EAGAIN && errno != EWOULDBLOCK) { last_errno = errno; return 0; }
  if (!*end) *end = sock_end(s);
  if (rt_net_wait(s->fd, s->desc, out, *end)) return 1;
  fail_with(ETIMEDOUT, "timed out"); return 0;
}
void rt_net_read(Str *o, int64_t id, int64_t max) {
  may_end_now();
  *o = (Str){"", 0, 0}; last_errno = 0; last_msg = 0;
  if (max < 1) { fail_with(EINVAL, "the size of a read must be at least 1"); return; }
  Sock s = sock_get(id, CONN);
  if (s.fd < 0) { fail_with(EBADF, "the connection is closed"); return; }
  if (max > 1 << 20) max = 1 << 20;
  char *own = 0, *b; ssize_t n; int64_t end = 0;
  if (s.tls) { b = own = malloc(max); if (!b) die_oom(); n = s.how->read(s.tls, b, max); }
  else for (;;) {
    // After a wait the task may be in another thread.
    b = max <= IO_ROOM ? io_room() : (own = malloc(max)); if (!b) die_oom();
    if (s.desc->dry) { s.desc->dry = 0; n = -1; errno = EAGAIN; }  // new data comes with an event
    else n = recv(s.fd, b, max, MSG_DONTWAIT);
    if (n >= 0) { s.desc->dry = n > 0 && n < max && !s.desc->over; break; }
    int e = errno; free(own); own = 0; errno = e;
    if (!sock_again(&s, 0, &end)) break;
  }
  if (n >= 0) { Str r = {b, n, 0}; rt_str_out(o, &r); }
  free(own); sock_put(id);
}
static int again_ready(Task *t) {
  Sock s = sock_get(t->conn, CONN); if (s.fd < 0) return 0;
  if (s.tls) { sock_put(t->conn); return 0; }
  t->desc = s.desc; t->fd = s.fd; t->limit = s.ns; t->keeps = 1; return t->again = 1;
}
void rt_net_write(int64_t id, Str *data) {
  may_end_now();
  last_errno = 0; last_msg = 0;
  Sock s = sock_get(id, CONN);
  if (s.fd < 0) { fail_with(EBADF, "the connection is closed"); return; }
  if (s.tls) { s.how->write(s.tls, data->p, data->n); sock_put(id); return; }
#ifdef MSG_NOSIGNAL
  int flags = MSG_NOSIGNAL | MSG_DONTWAIT;
#else
  int flags = MSG_DONTWAIT;
#endif
  for (int64_t at = 0, end = 0; at < data->n;) {
    ssize_t n = send(s.fd, data->p + at, data->n - at, flags);
    if (n >= 0) { at += n; end = 0; } else if (!sock_again(&s, 1, &end)) break;
  }
  sock_put(id);
}
void rt_net_finish(int64_t id) { Sock s = sock_get(id, CONN); if (s.fd >= 0) { if (s.tls) s.how->finish(s.tls); shutdown(s.fd, SHUT_WR); sock_put(id); } }
int64_t rt_net_port(int64_t id, int64_t kind) {
  Sock s = sock_get(id, kind); if (s.fd < 0) return 0;
  struct sockaddr_storage a; socklen_t n = sizeof a; char p[8] = "0";
  if (!getsockname(s.fd, (struct sockaddr *)&a, &n)) getnameinfo((struct sockaddr *)&a, n, 0, 0, p, sizeof p, NI_NUMERICSERV);
  sock_put(id); return atoi(p);
}
void rt_net_peer(Str *o, int64_t id) {
  *o = (Str){"", 0, 0};
  Sock s = sock_get(id, CONN); if (s.fd < 0) return;
  if (s.tls && s.how->peer) { const char *c = s.how->peer(s.tls); Str r = {(char *)c, strlen(c), 0}; rt_str_out(o, &r); sock_put(id); return; }
  struct sockaddr_storage a; socklen_t n = sizeof a; char h[128], p[8], b[150];
  if (!getpeername(s.fd, (struct sockaddr *)&a, &n) && !getnameinfo((struct sockaddr *)&a, n, h, sizeof h, p, sizeof p, NI_NUMERICHOST | NI_NUMERICSERV)) {
    Str r = {b, snprintf(b, sizeof b, strchr(h, ':') ? "[%s]:%s" : "%s:%s", h, p), 0}; rt_str_out(o, &r);
  }
  sock_put(id);
}

int64_t rt_udp_open(Str *host, int64_t port) {
  last_errno = 0; last_msg = 0;
  struct addrinfo *all = resolve(host, port, AI_PASSIVE);
  if (!all) return 0;
  int64_t id = 0;
  for (struct addrinfo *a = all; a && !id; a = a->ai_next) {
    int fd = socket(a->ai_family, SOCK_DGRAM, 0), wake[2];
    if (fd < 0) { last_errno = errno; continue; }
    if (bind(fd, a->ai_addr, a->ai_addrlen) || pipe(wake)) { last_errno = errno; close(fd); continue; }
    fcntl(fd, F_SETFD, FD_CLOEXEC); fcntl(wake[0], F_SETFD, FD_CLOEXEC); fcntl(wake[1], F_SETFD, FD_CLOEXEC);
    last_errno = 0; id = sock_add(fd, wake, UDP);
  }
  freeaddrinfo(all);
  return id;
}
void rt_udp_send(int64_t id, Str *host, int64_t port, Str *data) {
  may_end_now();
  last_errno = 0; last_msg = 0;
  struct addrinfo *all = resolve(host, port, 0), *a = all;
  if (!all) return;
  Sock s = sock_get(id, UDP);
  if (s.fd < 0) { fail_with(EBADF, "the socket is closed"); freeaddrinfo(all); return; }
  struct sockaddr_storage me = {0}; socklen_t k = sizeof me;
  getsockname(s.fd, (struct sockaddr *)&me, &k);
  while (a && a->ai_family != me.ss_family) a = a->ai_next;
  if (!a) fail_with(EAFNOSUPPORT, me.ss_family == AF_INET ? "the host has no IPv4 address, and this socket needs one" : "the host has no IPv6 address, and this socket needs one");
  else { ssize_t n; do n = sendto(s.fd, data->p, data->n, 0, a->ai_addr, a->ai_addrlen); while (n < 0 && errno == EINTR); if (n < 0) last_errno = errno; }
  freeaddrinfo(all); sock_put(id);
}
// The sender of the last packet. `from_port` is -1 when the time was up.
void rt_udp_recv(Str *o, int64_t id, int64_t ns) {
  may_end_now();
  *o = (Str){"", 0, 0}; last_errno = 0; last_msg = 0; from_port = -1;
  Sock s = sock_get(id, UDP);
  if (s.fd < 0) { fail_with(EBADF, "the socket is closed"); return; }
  int64_t end = rt_clock_mono() + ns;
  for (;;) {
    struct sockaddr_storage a; socklen_t m = sizeof a; char port[8];
    char *b = io_room(); ssize_t n = recvfrom(s.fd, b, IO_ROOM, MSG_DONTWAIT, (struct sockaddr *)&a, &m);
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
      int k = sock_wait(s.fd, s.wake[0], s.desc, 0, ns > 0 ? end : 0);
      if (k < 0) fail_with(EBADF, "the socket is closed");
      if (k > 0) continue;
      break;
    }
    if (n < 0) { if (errno == EINTR) continue; last_errno = errno; break; }
    if (getnameinfo((struct sockaddr *)&a, m, from_host, sizeof from_host, port, sizeof port, NI_NUMERICHOST | NI_NUMERICSERV)) continue;
    from_port = atoi(port);
    Str r = {b, n, 0}; rt_str_out(o, &r); break;
  }
  sock_put(id);
}
void rt_udp_host(Str *o) { Str r = {from_host, strlen(from_host), 0}; rt_str_copy(o, &r); }
int64_t rt_udp_port(void) { return from_port; }

// ---- open files and folders

// `how`: 0 read, 1 create, 2 append
int64_t rt_file_open(Str *path, int64_t how) {
  // These may be sockets, which Linux does not open by name.
  int own = -1;
  if (path->n < 12 && !frames) { char *c = cstr(path); own = !strcmp(c, "/dev/stdin") ? 0 : !strcmp(c, "/dev/stdout") ? 1 : !strcmp(c, "/dev/stderr") ? 2 : -1; free(c); }
  last_errno = 0; last_msg = 0;
  int fd = own >= 0 ? fcntl(own, F_DUPFD_CLOEXEC, 0) : at_open(path, how == 0 ? O_RDONLY : how == 1 ? O_WRONLY | O_CREAT | O_TRUNC : O_WRONLY | O_CREAT | O_APPEND);
  if (own >= 0 && fd < 0) last_errno = errno;
  return fd < 0 ? 0 : sock_add(fd, 0, FILE_);
}
void rt_file_read(Str *o, int64_t id, int64_t max) {
  *o = (Str){"", 0, 0}; last_errno = 0; last_msg = 0;
  if (max < 1) { fail_with(EINVAL, "the size of a read must be at least 1"); return; }
  Sock s = sock_get(id, FILE_);
  if (s.fd < 0) { fail_with(EBADF, "the file is closed"); return; }
  if (max > 1 << 20) max = 1 << 20;
  Str r = new_str_loose(max);
  ssize_t n;
  do n = read(s.fd, r.p, max); while (n < 0 && errno == EINTR);
  if (n < 0) last_errno = errno;
  if (n < max / 2) { if (n > 0) { Str part = {r.p, n, 0}; rt_str_out(o, &part); } rt_str_drop(&r); }  // a short one keeps no memory it does not need
  else { r.n = n; *o = r; }
  sock_put(id);
}
// Drops the first `keep` bytes of the text, and adds up to `max` bytes of the file. Its memory is used again.
// With `at`, they come from that position, and the position of the file stays. -1 is for the next ones.
static int64_t file_onto(Str *s, int64_t id, int64_t keep, int64_t max, int64_t at) {
  last_errno = 0; last_msg = 0;
  if (max < 1) { fail_with(EINVAL, "the size of a read must be at least 1"); return 0; }
  if (keep < 0 || keep > s->n) { fail_with(EINVAL, "there is nothing to keep at that position"); return 0; }
  Sock f = sock_get(id, FILE_);
  if (f.fd < 0) { fail_with(EBADF, "the file is closed"); return 0; }
  if (max > 1 << 20) max = 1 << 20;
  int64_t left = s->n - keep;
  if (s->own && size_of(s->own) >= (size_t)(left + max)) { memmove(s->own, s->p + keep, left); s->p = s->own; }
  else { Str r = new_str_loose(left + max); memcpy(r.p, s->p + keep, left); rt_str_drop(s); *s = r; }
  s->n = left;
  ssize_t n;
  do n = at < 0 ? read(f.fd, s->p + left, max) : pread(f.fd, s->p + left, max, at); while (n < 0 && errno == EINTR);
  if (n < 0) { if (at >= 0 && errno == ESPIPE) fail_with(ESPIPE, "this is no file with positions"); else last_errno = errno; n = 0; }
  s->n += n; sock_put(id);
  return n;
}
int64_t rt_file_next(Str *s, int64_t id, int64_t keep, int64_t max) { return file_onto(s, id, keep, max, -1); }
int64_t rt_file_at(Str *s, int64_t id, int64_t at, int64_t max) {
  if (at < 0) { last_errno = 0; last_msg = 0; fail_with(EINVAL, "a position in a file must be at least 0"); return 0; }
  return file_onto(s, id, s->n, max, at);
}
// A pipe that nobody reads any more is an error here, and does not stop the program.
static ssize_t write_quiet(int fd, const char *p, size_t n) {
#ifdef F_SETNOSIGPIPE
  // Here the signal may go to any thread.
  fcntl(fd, F_SETNOSIGPIPE, 1); return write(fd, p, n);
#else
  sigset_t pipe_, old, waiting; sigemptyset(&pipe_); sigaddset(&pipe_, SIGPIPE);
  pthread_sigmask(SIG_BLOCK, &pipe_, &old);
  ssize_t r = write(fd, p, n); int e = errno, sig;
  if (r < 0 && e == EPIPE) { sigpending(&waiting); if (sigismember(&waiting, SIGPIPE)) sigwait(&pipe_, &sig); }
  pthread_sigmask(SIG_SETMASK, &old, 0);
  errno = e; return r;
#endif
}
void rt_file_write(int64_t id, Str *data) {
  last_errno = 0; last_msg = 0;
  Sock s = sock_get(id, FILE_);
  if (s.fd < 0) { fail_with(EBADF, "the file is closed"); return; }
  struct stat st; int pipe = !fstat(s.fd, &st) && S_ISFIFO(st.st_mode);
  for (int64_t at = 0; at < data->n;) {
    ssize_t n = pipe ? write_quiet(s.fd, data->p + at, data->n - at) : write(s.fd, data->p + at, data->n - at);
    if (n >= 0) at += n; else if (errno != EINTR) { last_errno = errno; break; }
  }
  sock_put(id);
}
#define stat_ (here()->stat__)
// d: folder, f: file, l: link, p: pipe or socket, o: other
static char kind_of(mode_t m) { return S_ISDIR(m) ? 'd' : S_ISREG(m) ? 'f' : S_ISLNK(m) ? 'l' : S_ISFIFO(m) || S_ISSOCK(m) ? 'p' : 'o'; }
// Names with a zero after each and, with `kinds`, a letter before it.
typedef struct { char *p; size_t n, cap; } Buf;
static void buf_room(Buf *b, size_t n) {
  if (b->cap - b->n < n) { b->cap = (b->cap + n) * 2; b->p = realloc(b->p, b->cap); if (!b->p) die_oom(); }
}
// Adds the name of an entry to `b`, and with `kinds` a letter for its kind before it.
static void dir_entry(Buf *b, int fd, const char *name, int type, int kinds) {
  if (name[0] == '.' && (!name[1] || (name[1] == '.' && !name[2]))) return;
  size_t k = strlen(name) + 1;
  buf_room(b, k + 1);
  if (kinds) {
    struct stat st;
    b->p[b->n++] = type == DT_DIR ? 'd' : type == DT_REG ? 'f' : type == DT_LNK ? 'l' : type != DT_UNKNOWN ? 'o'
      : fstatat(fd, name, &st, AT_SYMLINK_NOFOLLOW) ? 'o' : kind_of(st.st_mode);
  }
  memcpy(b->p + b->n, name, k); b->n += k;
}
static void dir_read(Str *o, Str *path, int kinds) {
  *o = (Str){"", 0, 0};
  int fd = at_open(path, O_RDONLY | O_DIRECTORY); if (fd < 0) return;
  Buf b = {0};
#ifdef __linux__
  // `readdir` would do the same, but `fdopendir` needs three more calls and 32 KiB from `malloc` for every folder.
  struct { uint64_t ino, off; unsigned short size; unsigned char type; char name[]; } *e;
  _Alignas(8) char got[32768]; long n;
  while ((n = syscall(SYS_getdents64, fd, got, sizeof got)) > 0)
    for (long at = 0; at < n; at += e->size) { e = (void *)(got + at); dir_entry(&b, fd, e->name, e->type, kinds); }
  last_errno = n < 0 ? errno : 0; close(fd);
#else
  DIR *d = fdopendir(fd);
  if (!d) { last_errno = errno; close(fd); return; }
  for (struct dirent *e; errno = 0, e = readdir(d);) dir_entry(&b, fd, e->d_name, e->d_type, kinds);
  last_errno = errno; closedir(d);
#endif
  if (!last_errno) { Str r = {b.p ? b.p : "", b.n, 0}; rt_str_out(o, &r); }
  free(b.p);
}
void rt_dir_list(Str *o, Str *path) { dir_read(o, path, 0); }
void rt_dir_entries(Str *o, Str *path) { dir_read(o, path, 1); }
void rt_path_stat(Str *path) {
  At a; if (!at_path(path, 0, 1, &a)) return;
  if (fstatat(a.fd, a.name, &stat_, a.flags ? AT_SYMLINK_NOFOLLOW : 0)) last_errno = errno;
  at_end(&a);
}
// Where a path leads, from the root and without links
void rt_path_real(Str *o, Str *path) {
  *o = (Str){"", 0, 0};
  At a; if (!at_path(path, 0, 1, &a)) return;
#ifdef __APPLE__
  int fd = openat(a.fd, a.name, O_EVTONLY | O_CLOEXEC | (a.flags ? O_NOFOLLOW : 0));
#else
  int fd = openat(a.fd, a.name, O_PATH | O_CLOEXEC | (a.flags ? O_NOFOLLOW : 0));
#endif
  if (fd < 0) last_errno = errno;
  at_end(&a); if (fd < 0) return;
  char to[4097];
#ifdef __APPLE__
  ssize_t n = fcntl(fd, F_GETPATH, to) < 0 ? -1 : (ssize_t)strlen(to);
#else
  char name[40]; snprintf(name, sizeof name, "/proc/self/fd/%d", fd);
  ssize_t n = readlink(name, to, sizeof to - 1);
#endif
  if (n < 0) last_errno = errno; else { Str r = {to, n, 0}; rt_str_out(o, &r); }
  close(fd);
}
int64_t rt_stream(int64_t n) { if (fstat((int)n, &stat_)) memset(&stat_, 0, sizeof stat_); return isatty((int)n); }
int64_t rt_path_size(void) { return stat_.st_size; }
int64_t rt_path_kind(void) { return kind_of(stat_.st_mode); }
int64_t rt_path_device(void) { return stat_.st_dev; }
int64_t rt_path_inode(void) { return stat_.st_ino; }
// 0: changed, 1: read, 2: made, which Linux only tells file by file, so there it is 0
int64_t rt_path_time(int64_t which) {
#ifdef __APPLE__
  struct timespec t = which == 0 ? stat_.st_mtimespec : which == 1 ? stat_.st_atimespec : stat_.st_birthtimespec;
#else
  struct timespec t = which == 0 ? stat_.st_mtim : which == 1 ? stat_.st_atim : (struct timespec){0, 0};
#endif
  return t.tv_sec * 1000000000LL + t.tv_nsec;
}
void rt_path_make_dir(Str *path) {
  At a; if (!at_path(path, 0, 0, &a)) return;
  if (mkdirat(a.fd, a.name, 0777)) last_errno = errno;
  at_end(&a);
}
void rt_path_remove(Str *path) {
  At a; if (!at_path(path, 0, 0, &a)) return;
  // Linux says EISDIR for a folder, and macOS EPERM.
  if (unlinkat(a.fd, a.name, 0) && ((errno != EISDIR && errno != EPERM) || unlinkat(a.fd, a.name, AT_REMOVEDIR))) last_errno = errno;
  at_end(&a);
}
void rt_path_rename(Str *from, Str *to) {
  At a, b; if (!at_path(from, 0, 0, &a)) return;
  if (at_path(to, 1, 0, &b)) { if (renameat(a.fd, a.name, b.fd, b.name)) last_errno = errno; at_end(&b); }
  at_end(&a);
}

// ---- other programs

static int buf_read(Buf *b, int fd) {
  buf_room(b, 65536);
  ssize_t n = read(fd, b->p + b->n, b->cap - b->n);
  if (n > 0) b->n += n;
  return n > 0 || (n < 0 && (errno == EINTR || errno == EAGAIN));
}
static int pipe_new(int p[2]) {
#ifdef __APPLE__
  // Another thread may start a program between these calls, which then holds the pipe open until it ends.
  if (pipe(p)) return -1;
  fcntl(p[0], F_SETFD, FD_CLOEXEC); fcntl(p[1], F_SETFD, FD_CLOEXEC); return 0;
#else
  return pipe2(p, O_CLOEXEC);
#endif
}
extern char **environ;
// Overwrites the arguments and the environment, for a process that must not know them
void rt_forget(void) {
  for (int k = 0; k < 2; k++) for (char **p = k ? environ : g_argv; p && *p; p++) { memset(*p, 0, strlen(*p)); *p = 0; }
  g_argc = 0;
}
// `words` has a zero after each word.
static char **words_argv(Str *words, int64_t count) {
  char **argv = calloc(count + 1, sizeof *argv); if (!argv) die_oom();
  char *w = words->p;
  for (int64_t i = 0; i < count; i++) { argv[i] = w; w += strlen(w) + 1; }
  return argv;
}
// The environment of this program, then `pwd` if there is one, and the `count` entries of `more`. The last of those with one name counts.
static char **env_with(Str *more, int64_t count, char *pwd) {
  int64_t old = 0; while (environ[old]) old++;
  int64_t n = old + (pwd != 0) + count, k = 0;
  char **mine = words_argv(more, count), **all = calloc(n + 1, sizeof *all); if (!all) die_oom();
  memcpy(all, environ, old * sizeof *all); if (pwd) all[old] = pwd;
  memcpy(all + n - count, mine, count * sizeof *all); free(mine);
  for (int64_t i = 0; i < n; i++) {
    size_t name = strcspn(all[i], "=") + 1; int again = 0;
    for (int64_t j = i < old ? old : i + 1; j < n && !again; j++) again = !strncmp(all[i], all[j], name);
    if (!again) all[k++] = all[i];
  }
  all[k] = 0; return all;
}
// A path of a program means the same wherever the program starts, so that a limit on programs checks the one that runs.
static char *path_from_here(char *p) {
  char here[4097];
  if (!strchr(p, '/') || *p == '/' || !getcwd(here, sizeof here)) return 0;
  char *all = malloc(strlen(here) + strlen(p) + 2); if (!all) die_oom();
  sprintf(all, "%s/%s", here, p); return all;
}
static _Atomic pid_t runs_now; static _Atomic int runs_asked;
static void pass_on(int sig) { pid_t p = runs_now; if (p) kill(p, sig); else runs_asked = sig; }
int64_t rt_process(Str *words, int64_t count, Str *input, int64_t capture, Str *dir, Str *env, int64_t envs, Str *out, Str *err) {
  last_errno = 0; last_msg = 0; fflush(stdout);
  // -1 stands for a folder that is not there. The system would say the same as for a missing program.
  struct stat folder;
  if (*dir->p && (stat(dir->p, &folder) || !S_ISDIR(folder.st_mode))) return -1;
  char **argv = words_argv(words, count);
  // `water run` lets its program end by itself when the system asks both to stop.
  int runs = count > 2 && !strcmp(argv[0], "env") && !strcmp(argv[1], "WATER_RUN=");
  int fds[3][2] = {{-1, -1}, {-1, -1}, {-1, -1}}; pid_t pid = 0;
  posix_spawn_file_actions_t a; posix_spawn_file_actions_init(&a);
  if (capture) for (int i = 0; i < 3; i++) {
    if (pipe_new(fds[i])) { last_errno = errno; break; }
    posix_spawn_file_actions_adddup2(&a, fds[i][i ? 1 : 0], i);
  }
  // `water run --profile` still has to say where the time went when Ctrl+C has stopped the program.
  int profiled = !capture && count > 1 && !strncmp(argv[1], "WATER_PROFILE=", 14); struct sigaction no = {0}, was, term;
  posix_spawnattr_t at; posix_spawnattr_init(&at);
  if (profiled || runs) {
    sigset_t s; sigemptyset(&s); sigaddset(&s, SIGINT); posix_spawnattr_setsigdefault(&at, &s); posix_spawnattr_setflags(&at, POSIX_SPAWN_SETSIGDEF);
    no.sa_handler = SIG_IGN; sigaction(SIGINT, &no, &was);
    if (runs) { no.sa_handler = pass_on; sigaction(SIGTERM, &no, &term); }
  }
  char *path = 0, *pwd = 0, **with = environ;
  if (*dir->p) {
    path = path_from_here(argv[0]);
    // Programs look here for the folder they are in, as after a `cd`.
    char *real = realpath(dir->p, 0);
    if (real) { pwd = malloc(strlen(real) + 5); if (!pwd) die_oom(); sprintf(pwd, "PWD=%s", real); free(real); }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    int e = posix_spawn_file_actions_addchdir_np(&a, dir->p); if (!last_errno) last_errno = e;
#pragma clang diagnostic pop
  }
  if (envs || pwd) with = env_with(env, envs, pwd);
  if (!last_errno) last_errno = posix_spawnp(&pid, path ? path : argv[runs * 2], &a, &at, argv + runs * 2, with);
  if (with != environ) free(with);
  free(path); free(pwd);
  if (runs && !last_errno) { runs_now = pid; if (runs_asked) kill(pid, runs_asked); }
  posix_spawnattr_destroy(&at);
  posix_spawn_file_actions_destroy(&a); free(argv);
  if (capture) { for (int i = 0; i < 3; i++) if (fds[i][i ? 1 : 0] >= 0) close(fds[i][i ? 1 : 0]); }
  int in = fds[0][1], o = fds[1][0], e = fds[2][0];
  if (last_errno) { if (in >= 0) close(in); if (o >= 0) close(o); if (e >= 0) close(e); return 0; }
  if (capture) {
    // All three at once, because the program may wait for any of them.
    Buf bo = {0}, be = {0}; int64_t sent = 0;
    fcntl(in, F_SETFL, O_NONBLOCK);
    while (in >= 0 || o >= 0 || e >= 0) {
      if (in >= 0 && sent == input->n) { close(in); in = -1; continue; }
      struct pollfd ps[3] = {{in, POLLOUT, 0}, {o, POLLIN, 0}, {e, POLLIN, 0}};
      block_begin(); int k = poll(ps, 3, -1); block_end();
      if (k < 0) { if (errno == EINTR) continue; break; }
      if (ps[0].revents) {
        ssize_t n = write_quiet(in, input->p + sent, input->n - sent);
        if (n > 0) sent += n; else if (n < 0 && errno != EINTR && errno != EAGAIN) { close(in); in = -1; }
      }
      if (ps[1].revents && !buf_read(&bo, o)) { close(o); o = -1; }
      if (ps[2].revents && !buf_read(&be, e)) { close(e); e = -1; }
    }
    Str r = {bo.p ? bo.p : "", bo.n, 0}; rt_str_out(out, &r);
    r = (Str){be.p ? be.p : "", be.n, 0}; rt_str_out(err, &r);
    free(bo.p); free(be.p);
  }
  int st;
  int gone; block_begin(); while ((gone = waitpid(pid, &st, 0)) < 0 && errno == EINTR) {} block_end();
  if (gone < 0) { last_errno = errno; return 0; }
  if (profiled || runs) sigaction(SIGINT, &was, 0);
  if (runs) { runs_now = 0; sigaction(SIGTERM, &term, 0); }
  return WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st);
}
// Programs that run next to this one. An entry stays until `rt_child_stop`, so that its number never means another program.
typedef struct Child { struct Child *next; int64_t id; pid_t pid; int in, out, group; } Child;
static Child *children; static int64_t child_ids; static pthread_mutex_t child_lock = PTHREAD_MUTEX_INITIALIZER;
static int child_at(int64_t id, Child *c) {
  pthread_mutex_lock(&child_lock);
  Child *x = children; while (x && x->id != id) x = x->next;
  if (x) *c = *x;
  pthread_mutex_unlock(&child_lock);
  last_msg = 0; last_errno = x ? 0 : ESRCH; return x != 0;
}
int64_t rt_child_start(Str *words, int64_t count) {
  last_errno = 0; last_msg = 0; fflush(stdout);
  int in[2] = {-1, -1}, out[2] = {-1, -1}, group = 0; pid_t pid = 0;
  if (pipe_new(in) || pipe_new(out)) last_errno = errno;
  else {
    char **argv = words_argv(words, count);
    // The language server stops a macro together with the solver that it started. Elsewhere, Ctrl+C has to reach both, so they stay in one group.
    group = count > 2 && !strcmp(argv[0], "env") && !strcmp(argv[1], "WATER_GROUP=");
    posix_spawnattr_t at; posix_spawnattr_init(&at);
    if (group) { posix_spawnattr_setpgroup(&at, 0); posix_spawnattr_setflags(&at, POSIX_SPAWN_SETPGROUP); }
    posix_spawn_file_actions_t a; posix_spawn_file_actions_init(&a);
    posix_spawn_file_actions_adddup2(&a, in[0], 0); posix_spawn_file_actions_adddup2(&a, out[1], 1);
    last_errno = posix_spawnp(&pid, argv[group * 2], &a, &at, argv + group * 2, environ);
    posix_spawn_file_actions_destroy(&a); posix_spawnattr_destroy(&at); free(argv);
  }
  if (in[0] >= 0) close(in[0]);
  if (out[1] >= 0) close(out[1]);
  if (last_errno) { if (in[1] >= 0) close(in[1]); if (out[0] >= 0) close(out[0]); return 0; }
  Child *c = malloc(sizeof *c); if (!c) die_oom();
  pthread_mutex_lock(&child_lock);
  *c = (Child){children, ++child_ids, pid, in[1], out[0], group}; children = c;
  pthread_mutex_unlock(&child_lock);
  return c->id;
}
void rt_child_send(int64_t id, Str *data) {
  Child c; if (!child_at(id, &c)) return;
  for (int64_t at = 0; at < data->n;) {
    ssize_t n = write_quiet(c.in, data->p + at, data->n - at);
    if (n > 0) at += n; else if (errno != EINTR) { last_errno = errno; return; }
  }
}
int64_t rt_child_receive(int64_t id, int64_t max, int64_t ns, Str *out) {
  Child c; if (!child_at(id, &c)) return 0;
  struct pollfd p = {c.out, POLLIN, 0}; int64_t end = rt_clock_now() + ns;
  for (;;) {
    int64_t left = end - rt_clock_now(); if (left < 0) left = 0;
    int64_t ms = left / 1000000 + (left % 1000000 != 0);
    block_begin(); int r = poll(&p, 1, ms > 1000000000 ? 1000000000 : (int)ms); block_end();
    if (r > 0) break;
    if (r < 0 && errno != EINTR) { last_errno = errno; return 0; }
    if (!r && !left) return 0;
  }
  if (max < 0) max = 0;
  if (max > 1 << 20) max = 1 << 20;
  char *b = malloc(max + 1); if (!b) die_oom();
  ssize_t n; while ((n = read(c.out, b, max)) < 0 && errno == EINTR) {}
  if (n < 0) last_errno = errno; else { Str r = {b, n, 0}; rt_str_drop(out); rt_str_out(out, &r); }
  free(b); return n >= 0;
}
int64_t rt_child_stop(int64_t id) {
  pthread_mutex_lock(&child_lock);
  Child **p = &children; while (*p && (*p)->id != id) p = &(*p)->next;
  Child *c = *p; if (c) *p = c->next;
  pthread_mutex_unlock(&child_lock);
  if (!c) return 0;
  int st; pid_t pid = c->pid;
  // The pipes are closed last: many programs end by themselves when their input does, and the code would be a matter of luck.
  if (waitpid(pid, &st, WNOHANG) == 0) { kill(c->group ? -pid : pid, SIGKILL); while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {} }
  close(c->in); close(c->out); free(c);
  return WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st);
}
uint64_t rt_random(void) {
  uint64_t r;
  if (getentropy(&r, 8)) { fputs("the system has no random numbers\n", stderr); exit(1); }
  return r;
}

// ---- schedulers written in Water (`std.sched`)

// The threads of such a scheduler run a loop in Water. It takes the tasks that became ready from here, tells the scheduler about them, asks it for
// the next one, and has it run here. The scheduler has only numbers, and what it does with them cannot do harm: a number is good for one run, and
// only between the moment when the scheduler got it and that run.
enum { AWAY, IN_POOL, HANDED, RUNNING, SLOTS = 1024, SLOT_BITS = 26 };
// `word` is the number of the task and one of the states above. A slot stays forever, and gives each task another number.
typedef struct { _Atomic int64_t word; Task *task; int64_t next; } Slot;
static Slot *_Atomic slots[(1 << SLOT_BITS) / SLOTS]; static int64_t slot_count, slot_hole = -1; static pthread_mutex_t slot_lock = PTHREAD_MUTEX_INITIALIZER;
static Slot *slot_of(int64_t id) {
  int64_t at = id & ((1 << SLOT_BITS) - 1); Slot *all = id < 0 ? 0 : slots[at / SLOTS]; return all ? &all[at % SLOTS] : 0;
}
static int64_t slot_new(Task *t) {
  pthread_mutex_lock(&slot_lock);
  int64_t at = slot_hole;
  if (at < 0) {
    if (slot_count == 1 << SLOT_BITS) { fputs("cannot start a task: too many\n", stderr); exit(1); }
    at = slot_count++;
    if (at % SLOTS == 0) { Slot *all = calloc(SLOTS, sizeof *all); if (!all) die_oom(); slots[at / SLOTS] = all; }
    slot_of(at)->word = (at + (1LL << SLOT_BITS)) << 2;
  } else slot_hole = slot_of(at)->next;
  pthread_mutex_unlock(&slot_lock);
  Slot *s = slot_of(at); s->task = t; return s->word >> 2;
}
static void slot_free(int64_t id) {
  Slot *s = slot_of(id); pthread_mutex_lock(&slot_lock);
  s->word = ((id + (1LL << SLOT_BITS)) & (INT64_MAX >> 2)) << 2; s->task = 0; s->next = slot_hole; slot_hole = id & ((1 << SLOT_BITS) - 1);
  pthread_mutex_unlock(&slot_lock);
}
static void pool_ready(Task *t) {
  Pool *p = t->pool; t->next = 0;
  pthread_mutex_lock(&p->lock);
  slot_of(t->id)->word = t->id << 2 | IN_POOL;
  if (p->last) p->last->next = t; else p->first = t;
  p->last = t; int wake = p->sleeping > 0;
  if (wake) pthread_cond_signal(&p->wake);
  pthread_mutex_unlock(&p->lock);
}
Pool *rt_pool_new(int64_t workers) {
  if (workers < 1) rt_fail("std.sched", "a scheduler needs at least one worker", 37);
  pthread_once(&tasks_once, tasks_start);
  // One of our own threads waits for the system on behalf of all tasks.
  pthread_mutex_lock(&idle_lock); if (!runner_count) runner_new(); pthread_mutex_unlock(&idle_lock);
  Pool *p = calloc(1, sizeof *p); if (!p) die_oom();
  pthread_mutex_init(&p->lock, 0); pthread_mutex_init(&p->idle_lock, 0); pthread_cond_init(&p->wake, 0); p->users = workers; return p;
}
void rt_pool_enter(Pool *p) {
  Runner *w = runner_alloc();
  pthread_mutex_init(&w->q.lock, 0); w->pool = p; here()->runner_ = w; here()->base_ = 0;  // without the scheduler no task would go on, so its crash ends the program
}
void rt_pool_leave(Pool *p) {
  Runner *w = runner(); here()->runner_ = 0; __asm__ volatile("" : : : "memory"); free(w);
  pthread_mutex_lock(&p->lock); int last = ++p->left == p->users; pthread_mutex_unlock(&p->lock);
  if (last) { pthread_mutex_destroy(&p->lock); pthread_mutex_destroy(&p->idle_lock); pthread_cond_destroy(&p->wake); free(p); }
}
// The next task that the scheduler has to hear about, or -1
int64_t rt_pool_take(Pool *p) {
  pthread_mutex_lock(&p->lock);
  Task *t = p->first; int64_t id = -1;
  if (t) { p->first = t->next; if (!p->first) p->last = 0; id = t->id; slot_of(id)->word = id << 2 | HANDED; p->handed++; }
  pthread_mutex_unlock(&p->lock);
  return id;
}
int64_t rt_pool_told(Pool *p) { return p->told; }
// The scheduler may have another answer now than it had before.
void rt_pool_tell(Pool *p) {
  p->told++;
  if (p->sleeping) { pthread_mutex_lock(&p->lock); pthread_cond_broadcast(&p->wake); pthread_mutex_unlock(&p->lock); }
}
// Sleeps until a task becomes ready, or the scheduler heard more than when `told` was asked for. 0 when all is done.
int64_t rt_pool_wait(Pool *p, int64_t told) {
  pthread_mutex_lock(&p->lock);
  // The last worker that finds nothing to do
  if (p->sleeping == p->users - 1 && !p->first && !p->closed && p->told == told && !p->outside && !p->handed) {
    pthread_mutex_unlock(&p->lock); pthread_mutex_lock(&p->idle_lock);
    // A task elsewhere may still wake one of these, so only time can go on.
    int last = !p->idle[0].first; if (!last || !p->away) line_wake_all(&p->idle[last]);
    pthread_mutex_unlock(&p->idle_lock); pthread_mutex_lock(&p->lock);
  }
  p->sleeping++;
  while (!p->first && !p->closed && p->told == told) pthread_cond_wait(&p->wake, &p->lock);
  p->sleeping--; int on = p->first || !p->closed;
  pthread_mutex_unlock(&p->lock); return on;
}
// Waits until no other task of the same scheduler can go on, and with `last` until those that called this without it cannot either. 0 if this is no such task.
int64_t rt_pool_idle(int64_t last) {
  Task *me = parkable(); if (!me || !me->pool) return 0;
  Pool *p = me->pool; pthread_mutex_lock(&p->idle_lock);
  int r = line_wait_until(me, &p->idle[last], &p->idle_lock, INT64_MAX); pthread_mutex_unlock(&p->idle_lock);
  if (r == 2) raise_crash();
  return 1;
}
// Where a task that the scheduler has was started. Only tests know it.
void rt_pool_place(Str *o, int64_t id) {
  Slot *s = slot_of(id); const char *at = s && !(id >> 60) && s->word == (id << 2 | HANDED) && s->task->place ? s->task->place : "";
  Str e = {(char *)at, strlen(at), 0}; rt_str_copy(o, &e);
}
void rt_place(const char *at) { here()->place_ = at; }
void rt_pool_run(Pool *p, int64_t id) {
  Slot *s = slot_of(id); int64_t want = id << 2 | HANDED;
  if (!s || id >> 60 || !atomic_compare_exchange_strong(&s->word, &want, id << 2 | RUNNING))
    rt_fail("std.sched", "the scheduler gave a task that is not ready", 43);
  // The number was good, so the task is there, and nobody else runs it.
  Task *t = s->task; if (t->pool != p) rt_fail("std.sched", "the scheduler gave a task of another one", 40);
  p->handed--;
  // The task brings a state of its own, and the scheduler goes on with the one from before.
  char mine[offsetof(Here, runner_)]; memcpy(mine, here(), sizeof mine); run_task(runner(), t); memcpy(here(), mine, sizeof mine);
}
static void pool_close(Pool *p) { pthread_mutex_lock(&p->lock); p->closed = 1; pthread_cond_broadcast(&p->wake); pthread_mutex_unlock(&p->lock); }

// ---- scopes

typedef struct Thread { struct Thread *next; pthread_t th; struct Scope *in; void (*run)(Fn *); Fn f; int quiet, last; struct Chan *result; } Thread;
static void result_end(struct Chan *c); static struct Chan *result_of(Fn *f, Scope *s); static void promises_end(struct Chan *last); static void place_free(Scope *s);
static NOINLINE int begins_again(Fn *f) { Runner *w = runner(); return w && w->now && f == &w->now->f && w->now->again; }
static NOINLINE void run_fn(void (*run)(Fn *), Fn *f) { run(f); if (!begins_again(f)) rt_fn_drop(f); }
// What a task does. Its own scopes end here if it crashes inside a catch, or has to end. Returns 0 then.
static NOINLINE int run_top(void (*run)(Fn *), Fn *f, Catch *c, int quiet, int last) {
  if (!c && !stoppable) { run_fn(run, f); return 1; }
  volatile int done = 0; Base b; b.calls = 0; b.scopes = 0; b.arenas = b.arena = 0; b.dirs = 0; b.held = 0; b.quiet = quiet;
  Here *h = here(); h->catch_ = c; h->base_ = &b; h->quiet_ = quiet; h->last_ = last;
  if (!must_end(h) && !_setjmp(b.at)) { run_fn(run, f); done = 1; } else promises_end(0);
  h = here(); Nest *k = h->nest_; h->catch_ = 0; h->base_ = 0; h->nest_ = 0; h->quiet_ = h->last_ = 0;
  if (k) { pthread_mutex_lock(&c->table_lock); k->idle = c->idle; c->idle = k; pthread_mutex_unlock(&c->table_lock); }
  return done;
}
// Under the lock of the scope
static void task_gone(Scope *s) {
  if (--s->running) return;
  if (elsewhere(s, s->from)) { s->from->away--; rt_pool_tell(s->from); }
  line_wake_all(&s->ended);
}
static void *thread_main(void *p) {
  Thread *t = p; Scope *s = t->in;
  if (rt_thread_begins) rt_thread_begins();
  here()->turn_ = s->most ? s : 0;
  run_top(t->run, &t->f, s->in, t->quiet, t->last);
  if (t->result) result_end(t->result);
  if (here()->turn_) place_free(s);
  free(sb); free(io); free(spare); pages_leave();
  if (rt_thread_ends) rt_thread_ends();
  pthread_mutex_lock(&s->lock);
  t->next = s->done; s->done = t; task_gone(s);
  pthread_mutex_unlock(&s->lock);
  return 0;
}
static void task_main(Task *t) {
  switched_in(t); Runner *r; here()->turn_ = t->in->most ? t->in : 0;
  if (t->desc) { unhold(&t->desc->held); atomic_store_explicit(&t->desc->reader, 0, memory_order_relaxed); t->why = t->desc->late ? 2 : 1; t->keeps = 1; }
  for (int go = 1; go;) {
    t->again = 0;
    if (!run_top(t->run, &t->f, t->in->in, t->quiet, t->last)) go = -1;
    else if (!t->again) break;
    else {
      Desc *d = t->desc; pthread_mutex_lock(&d->lock); go = again_wait(t);
      if (go > 0) { leave_task(t); r = runner(); r->unlock = &d->lock; r->dead = t; switch_out(t, 1); }
      pthread_mutex_unlock(&d->lock); if (go < 0) unhold(&d->held);
      t->why = 1; if (!go) { go = 1; continue; }
    }
    if (t->conn) rt_net_close(t->conn, CONN);
    break;
  }
  if (t->keeps) { t->keeps = 0; sock_put(t->conn); }
  if (t->result) result_end(t->result);
  if (here()->turn_) place_free(t->in);
  leave_task(t); Scope *s = t->in; r = runner();
  pthread_mutex_lock(&s->lock);
  task_gone(s);
  r->unlock = &s->lock; r->dead = t;
  switch_out(t, 1);
}
Scope *rt_scope_new(void) {
  Scope *s = calloc(1, sizeof *s); if (!s) die_oom();
  pthread_mutex_init(&s->lock, 0); s->in = here()->catch_;
  Runner *w = runner(); if (w && w->now) s->pool = s->from = w->now->pool;  // tasks of a task stay with its scheduler
  return s;
}
Scope *rt_scope_threads(void) { Scope *s = rt_scope_new(); s->threads = 1; return s; }
Scope *rt_scope_pool(Pool *p) { Scope *s = rt_scope_new(); s->threads = 0; s->pool = p; s->owner = 1; return s; }
static void join_all(Thread *t) { while (t) { Thread *k = t->next; pthread_join(t->th, 0); free(t); t = k; } }
// What `main` starts after the other tasks had to end may go on as long as `main` itself.
static int late(void) { return stopping == 1 && here()->last_; }
static void thread_new(Scope *s, Later *x) {
  Thread *t = calloc(1, sizeof *t); if (!t) die_oom();
  t->f = x->f; t->run = x->run; t->in = s; t->quiet = x->quiet; t->last = x->last; t->result = x->result;
  pthread_mutex_lock(&s->lock);
  Thread *done = s->done; s->done = 0;
  // Under the lock, so that nobody joins the thread before `th` is set.
  int e = pthread_create(&t->th, 0, thread_main, t);
  if (e) { fprintf(stderr, "cannot start a task: %s\n", strerror(e)); exit(1); }
  pthread_mutex_unlock(&s->lock);
  join_all(done);
}
static void launch(Scope *s, Later *x) {
  if (s->threads) { thread_new(s, x); return; }
  Task *t = stack_new(); char *low = t->low; memset(t, 0, sizeof *t); t->low = low;
  Task *me = parkable(); if (me && me->gives) { t->conn = me->gives; me->gives = 0; }
  t->f = x->f; t->run = x->run; t->in = s; t->pool = s->pool; t->quiet = x->quiet; t->last = x->last; t->result = x->result; t->place = x->place; if (t->pool) t->id = slot_new(t);
  t->sp = first_frame((char *)t, t, task_main, rt_task_entry);
  ready(t);
}
// The task gets its own copy of everything the function captured.
void rt_spawn(Scope *s, void (*run)(Fn *), Fn *f) {
  for (Catch *c = s->in; c; c = c->outer) c->shared = 1;
  Later x = {.run = run, .quiet = here()->quiet_, .last = late(), .result = result_of(f, s), .place = here()->place_}; here()->place_ = 0;
  Arena *old = rt_arena_set(0); Side here_ = side_to(s->in); rt_fn_copy(&x.f, f); side_back(here_); rt_arena_set(old);
  if (!s->threads) pthread_once(&tasks_once, tasks_start);
  pthread_mutex_lock(&s->lock); if (!s->running++ && elsewhere(s, s->from)) s->from->away++;
  int wait = s->most && s->busy == s->most;
  if (wait) {
    Later *k = malloc(sizeof *k); if (!k) die_oom();
    *k = x; if (!s->later) s->later_end = &s->later;
    *s->later_end = k; s->later_end = &k->next;
  } else if (s->most) s->busy++;
  pthread_mutex_unlock(&s->lock);
  if (!wait) launch(s, &x);
}
void rt_scope_most(Scope *s, const char *pos, int64_t n) {
  if (n < 1) { char b[80]; rt_fail(pos, b, snprintf(b, sizeof b, "`at_once` must be at least 1, not %lld", (long long)n)); }
  s->most = n;
}
// A task ended, or waits for the result of another one. Those that had a place before come first.
static void place_free(Scope *s) {
  here()->turn_ = 0; pthread_mutex_lock(&s->lock);
  Later *k = 0;
  if (s->back.first) line_wake(&s->back);
  else if ((k = s->later)) s->later = k->next;
  else s->busy--;
  pthread_mutex_unlock(&s->lock);
  if (k) { launch(s, k); free(k); }
}
static void place_take(Scope *s) {
  pthread_mutex_lock(&s->lock); Wait w = {0}; int ended = 0;
  if (s->busy < s->most) s->busy++; else { line_add(&s->back, &w); ended = line_wait_as(&s->back, &s->lock, &w); }
  pthread_mutex_unlock(&s->lock); if (ended) raise_crash();
  here()->turn_ = s;
}
static void wait_for_tasks(Scope *s) {
  pthread_mutex_lock(&s->lock);
  // Tasks of others count as something outside of the scheduler.
  Task *me = parkable(); if (me && !elsewhere(s, me->pool)) me = 0;
  count_out(me, 1);
  while (s->running) line_wait(&s->ended, &s->lock);
  count_out(me, -1);
  Thread *done = s->done; s->done = 0;
  pthread_mutex_unlock(&s->lock); join_all(done);
}
// What `scope.on_exit` keeps until the block of the scope ends. `Exits` is on the stack of the function with that block. `tasks` is 0 for a handler.
typedef struct Exit { struct Exit *next; int64_t id; void (*run)(Fn *); Fn f; } Exit;
typedef struct Exits { Scope *tasks; Exit *last; int64_t ids; struct Exits *outer; Catch *in, *group; } Exits;
static _Atomic int64_t cleanups;  // how many are registered
static int cancels;  // whether the program ends the tasks of a scope anywhere
void rt_scope_open(Exits *s) { may_wait("a scope waits for its tasks"); Here *h = here(); s->outer = h->scopes_; s->in = h->catch_; s->group = 0; h->scopes_ = s; }
static void catch_begin(Catch *c, Catch *outer, int shield, int64_t max, const char *where) {
  if (!atomic_load_explicit(&caught_once, memory_order_relaxed)) caught_once = 1;
  c->outer = outer; c->kids = c->next = 0; c->group = 0; c->shield = shield; c->crashed = c->shared = 0; c->waits = 0; c->nests = c->idle = 0; c->all = 0; c->used = c->room = 0; c->msg = c->at = 0;
  c->max = max == INT64_MAX ? -1 : max < 0 ? 0 : max; c->where = where; c->spent = 0; c->counts = !shield && (c->max >= 0 || (outer && outer->counts));
  pthread_mutex_init(&c->lock, 0); pthread_mutex_init(&c->table_lock, 0);
  if (outer && !shield) { pthread_mutex_lock(&tree_lock); c->next = outer->kids; outer->kids = c; pthread_mutex_unlock(&tree_lock); }
}
static void chan_leave(struct Chan *c); static void hold_end(Hold *k, int crashed);
// Gives back all memory in it, and the handles of channels.
static void catch_end(Catch *c) {
#ifdef __SANITIZE_ADDRESS__
  if (c->counts) {  // for the tests: what `catch.limit` has counted is what is there
    int64_t n = 0;
    for (Nest *k = c->nests; k; k = k->next) for (Page *p = k->first; p; p = p->next) n += PAGE_;
    for (int64_t i = 0; i < c->room; i++) if (c->all[i].what && !(c->all[i].what & 1)) n += size_of((void *)c->all[i].what);
    if (n != c->spent) { fprintf(stderr, "a catch has %lld bytes, and counted %lld\n", (long long)n, (long long)c->spent); abort(); }
  }
#endif
  if (c->outer && !c->shield) { if (c->counts) spend(c->outer, -c->spent); pthread_mutex_lock(&tree_lock); Catch **at = &c->outer->kids; while (*at != c) at = &(*at)->next; *at = c->next; pthread_mutex_unlock(&tree_lock); }
  Here *h = here(); h->catch_ = 0; h->base_ = 0; h->nest_ = 0;
  for (int64_t i = 0; i < c->room; i++) {
    uintptr_t what = c->all[i].what; if (!what) continue;
    if (what & 1) for (int64_t k = c->all[i].n; k > 0; k--) chan_leave((struct Chan *)(what - 1)); else heap_free((void *)what);
  }
  if (c->all != c->few) free(c->all);
  nests_end(c); pthread_mutex_destroy(&c->lock); pthread_mutex_destroy(&c->table_lock);
}
// The tasks of this scope can be ended, so what they take is kept apart.
void rt_scope_group(Exits *s) {
  if (!cancels || !s->tasks) return;
  Catch *g = malloc(sizeof *g); if (!g) die_oom();
  catch_begin(g, s->in, 0, INT64_MAX, 0); g->group = g->shared = 1; s->group = s->tasks->in = g;
}
static void group_end(Exits *s) {
  Catch *g = s->group; if (!g) return;
  Here *h = here(); Base *base = h->base_; Nest *nest = h->nest_; s->group = 0;
  catch_end(g); free(g); h->catch_ = s->in; h->base_ = base; h->nest_ = nest;
}
// The tasks of the scope end the next time they wait, with all in them. Later ones do not start.
void rt_scope_cancel(Exits *s) { Catch *g = s->group; if (g && !atomic_exchange(&g->crashed, 1)) { some_end = 1; end_group(g); } }
static void stops_start(void);
static pthread_mutex_t exit_lock = PTHREAD_MUTEX_INITIALIZER;
int64_t rt_on_exit(Exits *s, void (*run)(Fn *), Fn *f) {
  Exit *e = malloc(sizeof *e); if (!e) die_oom();
  Arena *old = rt_arena_set(0); Side here_ = side_to(s->in); here()->loose_++; rt_fn_copy(&e->f, f); here()->loose_--; side_back(here_); rt_arena_set(old);
  e->run = run; if (stoppable) stops_start();
  cleanups++; pthread_mutex_lock(&exit_lock);
  int64_t id = e->id = ++s->ids; e->next = s->last; s->last = e;
  pthread_mutex_unlock(&exit_lock);
  return id;
}
// Whether the cleanup was still waiting. Then it never runs.
int64_t rt_exit_cancel(Exits *s, int64_t id) {
  pthread_mutex_lock(&exit_lock);
  Exit **at = &s->last; while (*at && (*at)->id > id) at = &(*at)->next;
  Exit *e = *at; if (e && e->id == id) *at = e->next; else e = 0;
  pthread_mutex_unlock(&exit_lock);
  if (!e) return 0;
  cleanups--; Side here_ = side_to(s->in); rt_fn_drop(&e->f); side_back(here_); free(e); return 1;
}
typedef struct { Str msg, at; } Crash;
// What a catch runs: the code, with the places for its result and for the value of a `return`, and how to free these
typedef struct { int64_t (*run)(void *, void *, void *); void *env, *out, *back; void (*drop_out)(void *), (*drop_back)(void *); Crash *why; int64_t max; const char *where; } Caught;
static int64_t run_caught(Caught *x, int shield);
static int64_t run_exit(void *e, void *a, void *b) { (void)a; (void)b; ((Exit *)e)->run(&((Exit *)e)->f); return 0; }
// After a crash, each cleanup gets a catch of its own, and what its function captured goes with the heap that ends.
static void scope_end(Exits *s, int crashed) {
  Scope *t = s->tasks;
  for (;;) {
    // A cleanup may start tasks and register more cleanups.
    if (t) wait_for_tasks(t);
    if (!crashed && must_end(here())) raise_crash();
    if (s->group) s->group->crashed = 0;  // a cleanup may start tasks after a cancel, too
    pthread_mutex_lock(&exit_lock);
    Exit *e = s->last; if (e) s->last = e->next;
    pthread_mutex_unlock(&exit_lock);
    if (!e) break;
    Exit x = *e; free(e); Arena *old = rt_arena_set(0);
    here()->quiet_++;
    if (crashed) run_caught(&(Caught){.run = run_exit, .env = &x, .max = INT64_MAX}, 1); else run_fn(x.run, &x.f);
    here()->quiet_--; cleanups--; rt_arena_set(old);
  }
  here()->scopes_ = s->outer; group_end(s);
  if (t) { if (t->owner) pool_close(t->pool); pthread_mutex_destroy(&t->lock); free(t); }
}
void rt_scope_end(Exits *s) { scope_end(s, 0); }
// This runs on top of the frames that crashed. They are still in place, and the scopes in them with all that their cleanups use.
static NOINLINE _Noreturn void raise_crash(void) {
  Here *h = here(); Base *b = h->base_; h->current_ = 0; h->move_ = 0; h->ended_ = 0; h->loose_ = 0;
  if (h->held_ && h->held_ != b->held) hold_end(h->held_, 1);
  while (h->frames_ != b->dirs) rt_fs_leave();
  while (here()->scopes_ != b->scopes) scope_end(here()->scopes_, 1);
  while (here()->arenas_ != b->arenas) rt_arena_free(here()->arenas_);
  h = here(); h->callbacks_ = b->calls; h->current_ = b->arena; h->quiet_ = b->quiet; _longjmp(b->at, 1);
}

// ---- channels: a ring buffer that tasks share. A Water value is a handle, and the last one frees the channel.

typedef struct Chan {
  _Atomic int64_t handles; int64_t arc;  // as in `Arc`
  pthread_mutex_t lock; Line not_full, not_empty;
  _Atomic int64_t word, waits;  // for AtomicInt and locks
  int closed; int64_t cap, head, n, size; void (*drop)(void *); char *slots;
  char *broken;  // where a crash left the value of a lock half changed
} Chan;
enum { CHAN_OK, CHAN_CLOSED, CHAN_FULL, CHAN_EMPTY = CHAN_FULL };
// `chan_state` is that of the last recv.
void rt_chan_new(Chan **o, const char *pos, int64_t cap, int64_t size, void (*drop)(void *)) {
  if (cap < 1) { char b[80]; rt_fail(pos, b, snprintf(b, sizeof b, "a channel needs a capacity of at least 1, not %lld", (long long)cap)); }
  int64_t bytes; Chan *c = calloc(1, sizeof *c);
  if (!c || __builtin_mul_overflow(cap, size, &bytes) || !(c->slots = malloc(bytes ? bytes : 1))) die_oom();
  if (here()->catch_) known(here()->catch_, (uintptr_t)c | 1);
  c->handles = 1; c->cap = cap; c->size = size; c->drop = drop;
  pthread_mutex_init(&c->lock, 0);
  *o = c;
}

// The value of an `Arc`. Its handles are those of channels, and `arc` tells the two apart: one more than the size of the value, and 0 in a channel.
//
// The value never changes while there is a second handle, so nobody needs a lock. `home` is the catch whose heap has the memory of the value, or 0 if that is
// outside of all. Only a value with a single handle can have a home, and it leaves it before there is a second one.
typedef struct { _Atomic int64_t handles; int64_t arc; void (*drop)(void *); Catch *home; char value[]; } Arc;
_Static_assert(__builtin_offsetof(Arc, value) == 32, "the compiler counts on this place");
static Arc *arc_alloc(int64_t size, void (*drop)(void *)) {
  Arc *c = heap_new(sizeof *c + size); if (!c) die_oom();
  c->handles = 1; c->arc = size + 1; c->drop = drop; c->home = drop ? here()->catch_ : 0;
  Catch *k = here()->catch_; if (k) known(k, (uintptr_t)c | 1);
  return c;
}
static NOINLINE void arc_leave_home(Arc *c) { Side side = side_to(c->home); move_value(c->drop, c->value, &(Move){0}); side_back(side); c->home = 0; }
// Moves the value at `v` into a new one.
void rt_arc_new(Chan **o, void *v, int64_t size, void (*drop)(void *)) { Arc *c = arc_alloc(size, drop); memcpy(c->value, v, size); *o = (Chan *)c; }
int64_t rt_arc_same(Chan **a, Chan **b) { return *a == *b; }
// Before a change through the handle at `a`: if others have the value, too, this handle gets a copy of it. The old handle goes to `old`, because the statement
// may still use what it has read from the old value.
void rt_arc_own(Chan **a, void (*copy)(void *, void *), Chan **old) {
  Arc *c = (Arc *)*a; *old = 0;
  // A value from outside of this catch cannot change in place, because a crash would leave parts of this heap in it.
  if (c->handles == 1 && (!c->drop || c->home == here()->catch_)) return;
  Arc *n = arc_alloc(c->arc - 1, c->drop);
  if (c->drop) { Arena *arena = rt_arena_set(0); copy(n->value, c->value); rt_arena_set(arena); } else memcpy(n->value, c->value, c->arc - 1);
  *a = (Chan *)n; *old = (Chan *)c;
}
static void arc_free(Arc *c) {
  if (c->drop && !c->home) { Side side = side_to(0); c->drop(c->value); side_back(side); }
  // In the heap of another catch, everything goes at its end.
  else if (c->drop && c->home == here()->catch_) c->drop(c->value);
  heap_free(c);
}

void rt_chan_copy(Chan **o, Chan **a) {
  Chan *c = *a; *o = c; if (!c) return;
  if (c->arc && ((Arc *)c)->home) arc_leave_home((Arc *)c);
  c->handles++; Catch *k = here()->catch_; if (k) known(k, (uintptr_t)c | 1);
}
void rt_chan_drop(Chan **a) {
  Chan *c = *a; if (!c) return;
  Here *h = here(); Catch *k = h->catch_;
  if (k) {
    Move *m = h->move_; uintptr_t me = (uintptr_t)c | 1;
    if (m && m->in) { known(k, me); return; }
    if (m) {
      forgotten(k, me); if (m->to) known(m->to, me);
      // What is in it moves along.
      Arc *v = (Arc *)c; if (c->arc && v->home) { v->drop(v->value); v->home = m->to; }
      return;
    }
    forgotten(k, me);
  }
  chan_leave(c);
}
static void chan_leave(Chan *c) {
  if (--c->handles) return;
  if (c->arc) { arc_free((Arc *)c); return; }
  // What is in a channel belongs to no catch.
  if (c->drop && c->n && !c->broken) { Side here_ = side_to(0); for (int64_t i = 0; i < c->n; i++) c->drop(c->slots + (c->head + i) % c->cap * c->size); side_back(here_); }
  pthread_mutex_destroy(&c->lock);
  free(c->broken); free(c->slots); free(c);
}
// Moves the value at `v` into the channel, unless the result is not CHAN_OK.
int64_t rt_chan_send(Chan **a, void *v, int64_t wait) {
  if (wait) may_wait("`send` can wait");
  may_end_now();
  Chan *c = *a; int64_t turn = 0; int r = CHAN_OK, own = c->drop && here()->catch_;
  if (own) move_value(c->drop, v, &(Move){0});
  pthread_mutex_lock(&c->lock);
  while (wait && !c->closed && c->n == c->cap) if (line_wait_turn(&c->not_full, &c->lock, &turn)) {
    pthread_mutex_unlock(&c->lock); if (own) move_value(c->drop, v, &(Move){.in = 1}); raise_crash();
  }
  if (c->closed) r = CHAN_CLOSED;
  else if (c->n == c->cap) r = CHAN_FULL;
  else { memcpy(c->slots + (c->head + c->n++) % c->cap * c->size, v, c->size); line_wake(&c->not_empty); }
  pthread_mutex_unlock(&c->lock);
  if (own && r != CHAN_OK) move_value(c->drop, v, &(Move){.in = 1});
  return r;
}
// Leaves zeros when there is no value.
void rt_chan_recv(Chan **a, void *o, int64_t wait) {
  if (wait) may_wait("`recv` can wait");
  may_end_now();
  Chan *c = *a; int64_t turn = 0;
  pthread_mutex_lock(&c->lock);
  while (wait && !c->closed && !c->n) if (line_wait_turn(&c->not_empty, &c->lock, &turn)) { pthread_mutex_unlock(&c->lock); raise_crash(); }
  int got = c->n > 0;
  if (got) {
    memcpy(o, c->slots + c->head * c->size, c->size); c->head = (c->head + 1) % c->cap; c->n--;
    chan_state = CHAN_OK; line_wake(&c->not_full);
  } else { memset(o, 0, c->size); chan_state = c->closed ? CHAN_CLOSED : CHAN_EMPTY; }
  pthread_mutex_unlock(&c->lock);
  if (got && c->drop && here()->catch_) move_value(c->drop, o, &(Move){.in = 1});
}
// The result of a task: a channel for one value, which is never empty again while there is a second handle. The task has a handle as long as `waits` is 1,
// and `word` is its scope, once it has started. Until `rt_task_told`, `head` is the result that was promised before: a handler for `Scope` may start other tasks first,
// or run the function in its place.
void rt_task_new(Chan **o, int64_t size, void (*drop)(void *)) {
  rt_chan_new(o, "", 1, size, drop); Chan *c = *o;
  c->handles = 2; c->waits = 1; Here *h = here(); c->head = (int64_t)h->promised_; h->promised_ = c;
}
// What a handler for `Scope` did not start has nobody to tell when it ends. After a crash in the handler, this is for all that came after `last`.
static void promises_end(Chan *last) {
  Here *h = here();
  for (Chan *c; (c = h->promised_) != last;) { h->promised_ = (Chan *)c->head; c->head = 0; if (!c->word) result_end(c); }
}
void rt_task_told(Chan **a) { promises_end((Chan *)(*a)->head); }
// The result that the function brings: it has a handle.
static Chan *result_of(Fn *f, Scope *s) {
  for (Chan *c = here()->promised_; c && f->env; c = (Chan *)c->head)
    if (!c->word) for (int64_t i = 0; i < f->env->type->size / 8; i++) if (((void **)f->env)[i] == c) { c->word = (int64_t)s; return c; }
  return 0;
}
// The end of the task. If it had to end early, there is no result.
static void result_end(Chan *c) {
  pthread_mutex_lock(&c->lock);
  c->waits = 0; c->closed = 1; line_wake_all(&c->not_empty); int64_t left = --c->handles;
  pthread_mutex_unlock(&c->lock);
  if (!left) { c->handles = 1; chan_leave(c); }
}
// Moves the value at `v` into the result. The handle at `a` is gone then, so that the last `join` can take the value and needs no copy.
void rt_task_give(Chan **a, void *v) {
  Chan *c = *a; if (!c) return;
  Catch *k = here()->catch_; *a = 0;
  if (k) { if (c->drop) move_value(c->drop, v, &(Move){0}); forgotten(k, (uintptr_t)c | 1); }
  pthread_mutex_lock(&c->lock);
  memcpy(c->slots, v, c->size); c->n = 1; line_wake_all(&c->not_empty); int64_t left = --c->handles;
  pthread_mutex_unlock(&c->lock);
  if (!left) { c->handles = 1; chan_leave(c); }
}
void rt_task_join(Chan **a, void *o, void (*copy)(void *, void *), Str *at) {
  may_wait("`join` can wait"); may_end_now();
  Chan *c = *a; Scope *s = here()->turn_; const char *why = 0;
  pthread_mutex_lock(&c->lock);
  if (!c->n && s && c->word == (int64_t)s) { pthread_mutex_unlock(&c->lock); place_free(s); pthread_mutex_lock(&c->lock); } else s = 0;
  Task *me = parkable(); if (me && (c->n || !c->word || !elsewhere((Scope *)c->word, me->pool))) me = 0;
  count_out(me, 1);  // for the result of a task that another scheduler has, as in `wait_for_tasks`
  while (!c->n && !why) {
    if (c->closed) why = "this task did not run to its end, so it has no result";
    else if (c->handles == 1) why = "this task did not run to its end, so it has no result";
    else { Wait w = {0}; line_add(&c->not_empty, &w); if (line_wait_as(&c->not_empty, &c->lock, &w)) { pthread_mutex_unlock(&c->lock); count_out(me, -1); raise_crash(); } }
  }
  count_out(me, -1);
  int last = c->handles == 1 + c->waits;
  if (!why && !last) { here()->loose_++; Arena *old = rt_arena_set(0); if (copy) copy(o, c->slots); else memcpy(o, c->slots, c->size); rt_arena_set(old); here()->loose_--; }
  if (!why && last) { memcpy(o, c->slots, c->size); c->n = 0; }
  pthread_mutex_unlock(&c->lock);
  if (why) rt_fail(at->p, why, strlen(why));
  if (last && c->drop && here()->catch_) move_value(c->drop, o, &(Move){.in = 1});
  if (s) place_take(s);
}
int64_t rt_chan_state(void) { return chan_state; }
void rt_chan_close(Chan **a) {
  Chan *c = *a;
  pthread_mutex_lock(&c->lock);
  c->closed = 1; line_wake_all(&c->not_full); line_wake_all(&c->not_empty);
  pthread_mutex_unlock(&c->lock);
}

// ---- locks: a `Mutex` or an `RwLock` is a channel with one slot, which has the value

// `word` has these bits, and above them how many readers are inside.
//
// Whoever finds the lock free takes it, also if others wait in the line, because waking a task takes much longer than most tasks have the lock. So that nobody
// waits forever, a task at the head of the line can shut the lock after `LONG_WAIT`: then nobody else gets in before it. A task that wants to change the
// value while only readers are in its way does so after `READERS_GO_ON`. A single long read would hold up all readers otherwise, since the change has to wait
// for its end anyway. `waits` is the time since when such a task is at the head, or 0. Readers that leave look at it.
enum { L_HELD = 1, L_LINE = 2, L_SHUT = 4, L_BROKEN = 8, L_READER = 16, LONG_WAIT = 1000000, READERS_GO_ON = 3000000, LOCK_SPINS = 40 };
static _Noreturn void held_fail(const char *what) {
  char b[160]; Str *at = here()->held_->at; rt_fail(cstr(at), b, snprintf(b, sizeof b, "%s, and the function that opens this lock must not: take what you need out of the lock first", what)); __builtin_unreachable();
}
// `mine` is set for the one who shut the lock.
static int lock_try(Chan *c, int changes, int mine) {
  int64_t w = c->word;
  for (;;) {
    if (w & L_HELD || (w & L_SHUT && !mine) || (changes && w >= L_READER)) return 0;
    int64_t to = changes ? w | L_HELD : w + L_READER; if (mine) to &= ~(int64_t)L_SHUT;
    if (atomic_compare_exchange_weak(&c->word, &w, to)) return 1;
  }
}
// Under `c->lock`. The one who shut the lock waits in `not_full`, and the others in `not_empty`. Readers at the head go together, and the next one who
// changes the value after them, so that it can shut the lock.
static void lock_wake(Chan *c) {
  if (c->not_full.first) { line_wake(&c->not_full); return; }
  Line *l = &c->not_empty; while (l->first && !l->first->changes) line_wake(l);
  line_wake(l);
}
static NOINLINE void lock_wake_next(Chan *c) { pthread_mutex_lock(&c->lock); lock_wake(c); pthread_mutex_unlock(&c->lock); }
// Returns 1 if the wait was ended, and the lock is not taken then.
static NOINLINE int lock_wait(Chan *c, int changes) {
  for (int i = 0; i < LOCK_SPINS; i++) { if (lock_try(c, changes, 0)) return 0; relax(); }
  int shut = 0, waited = 0, ended = 0; int64_t since = 0;
  pthread_mutex_lock(&c->lock);
  for (;;) {
    // From here on, whoever leaves the lock looks at the line.
    c->word |= L_LINE; if (lock_try(c, changes, shut)) break;
    int64_t now = rt_clock_mono(); if (!since) since = now;
    int first = waited || !c->not_empty.first, readers = changes && !(c->word & L_HELD);
    if (!shut && first && now - since > (readers ? READERS_GO_ON : LONG_WAIT) && !(atomic_fetch_or(&c->word, L_SHUT) & L_SHUT)) { shut = 1; continue; }
    if (first) c->waits = changes && !shut ? since : 0;
    Line *l = shut ? &c->not_full : &c->not_empty; Wait me = {.changes = changes}; if (waited) line_first(l, &me); else line_add(l, &me);
    if ((ended = line_wait_as(l, &c->lock, &me))) { if (shut) c->word &= ~(int64_t)L_SHUT; lock_wake(c); break; }
    waited = 1;
  }
  // A reader opens the lock again as soon as it is in. Nobody else wakes those who came to the line meanwhile, if other reads always overlap.
  if (shut && !changes && !ended) lock_wake(c);
  if (!c->not_empty.first && !c->not_full.first) { c->word &= ~(int64_t)L_LINE; c->waits = 0; }
  pthread_mutex_unlock(&c->lock); return ended;
}
// Others still read. Wakes the one who has waited for long enough, so that it shuts the lock.
static NOINLINE void lock_look(Chan *c) { int64_t t = c->waits; if (t && rt_clock_mono() - t > READERS_GO_ON) lock_wake_next(c); }
static inline void lock_leave(Chan *c, int changes) {
  int64_t w = changes ? atomic_fetch_and(&c->word, ~(int64_t)L_HELD) : atomic_fetch_sub(&c->word, L_READER);
  if (__builtin_expect(w & L_LINE, 0)) { if (changes || w / L_READER == 1) lock_wake_next(c); else lock_look(c); }
}
// With a scheduler written in Water, each lock is a place where another task can go first.
static NOINLINE void give_way(Task *t) { leave_task(t); runner()->again = t; switch_out(t, 0); switched_in(t); }
// Does not return if a crash or a stop ends the task before it has the lock.
static inline void lock_take(Chan *c, int changes) {
  may_wait("taking another lock can wait"); may_end_now();
  Runner *r = runner(); if (__builtin_expect(r && r->pool, 0)) { Task *t = parkable(); if (t) { give_way(t); may_end_now(); } }
  if (changes) { int64_t w = 0; if (atomic_compare_exchange_strong(&c->word, &w, L_HELD)) return; }
  else if (!(atomic_fetch_add(&c->word, L_READER) & (L_HELD | L_SHUT))) return;
  else lock_leave(c, 0);
  if (lock_wait(c, changes)) raise_crash();
}
// Moves the value at `v` into a new lock.
void rt_lock_new(Chan **o, void *v, int64_t size, void (*drop)(void *)) {
  rt_chan_new(o, "", 1, size, drop); Chan *c = *o;
  if (drop && here()->catch_) move_value(drop, v, &(Move){0});
  memcpy(c->slots, v, size); c->n = 1;
}
// Gives the place of the value. `at` is where the program opens the lock.
void *rt_lock_enter(Hold *k, Chan **a, int64_t changes, Str *at) {
  Chan *c = *a; lock_take(c, changes);
  if (__builtin_expect(c->word & L_BROKEN, 0)) {
    char b[512]; int n = snprintf(b, sizeof b, "the value in this lock may be half changed, because a crash at %s ended the function that changed it; `sync.set` puts in a new one", c->broken);
    lock_leave(c, changes); rt_fail(cstr(at), b, n < (int)sizeof b ? n : (int)sizeof b - 1);
  }
  Here *h = here(); *k = (Hold){.lock = c, .changes = changes, .at = at}; h->held_ = k;
  if (changes) { k->arena = rt_arena_set(0); k->side = side_to(0); }
  return c->slots;
}
static void hold_end(Hold *k, int crashed) {
  Chan *c = k->lock; here()->held_ = 0;
  if (crashed && k->changes) { free(c->broken); c->broken = k->why; c->word |= L_BROKEN; }
  lock_leave(c, k->changes);
}
// `out` is the result of the function, which was made outside of the `catch` around this.
void rt_lock_leave(Hold *k, void *out, void (*drop)(void *)) {
  if (k->changes) { rt_arena_set(k->arena); if (k->side.c) side_back(k->side); }
  free(k->why); k->why = 0; hold_end(k, 0);
  if (drop && k->changes && here()->catch_) move_value(drop, out, &(Move){.in = 1});
}
// Moves the value at `v` into the lock, in place of the one that is there. After a crash nobody knows what the old one still owns, so its memory stays.
void rt_lock_set(Chan **a, void *v) {
  Chan *c = *a; lock_take(c, 1); int whole = !(c->word & L_BROKEN); char *old = 0;
  if (c->drop && here()->catch_) move_value(c->drop, v, &(Move){0});
  if (c->drop && whole) { old = malloc(c->size ? c->size : 1); if (!old) die_oom(); memcpy(old, c->slots, c->size); }
  memcpy(c->slots, v, c->size); if (!whole) { free(c->broken); c->broken = 0; c->word &= ~(int64_t)L_BROKEN; }
  lock_leave(c, 1);
  if (old) { Arena *arena = rt_arena_set(0); Side side = side_to(0); c->drop(old); side_back(side); rt_arena_set(arena); free(old); }
}

// ---- catch

static NOINLINE int64_t run_caught(Caught *x, int shield) {
  Catch c; Base b; Here *h = here(); Catch *outer = h->catch_; Base *base = h->base_; Nest *nest = h->nest_; struct Chan *promised = h->promised_;
  catch_begin(&c, outer, shield, x->max, x->where);
  b.calls = h->callbacks_; b.scopes = h->scopes_; b.arenas = h->arenas_; b.arena = h->current_; b.dirs = h->frames_; b.held = h->held_; b.quiet = h->quiet_;
  int64_t how; Move m = {0, outer, nest};
  if (!_setjmp(b.at)) {
    h->catch_ = &c; h->base_ = &b; h->nest_ = 0;
    how = x->run(x->env, x->out, x->back);
    void (*drop)(void *) = how == 0 ? x->drop_out : how == 2 ? x->drop_back : 0;
    if (drop) move_value(drop, how ? x->back : x->out, &m);
    nest = m.nest;
  } else { how = 1; nest = m.nest; promises_end(promised); }
  catch_end(&c); h = here();
  h->catch_ = outer; h->base_ = base; h->nest_ = nest;
  // If the crash was further outside, or all has to end, it goes on there.
  int over = how == 1 && !shield && leavable(h) && (is_over(outer) || !c.crashed);
  if (how == 1 && x->why && !over) {
    if (!c.at) { c.msg = kept_text("the tasks around this have ended", 32); c.len = 32; c.at = kept_text("", 0); }
    Str p = {c.msg, c.len, 0}, q = {c.at, strlen(c.at), 0}; rt_str_out(&x->why->msg, &p); rt_str_out(&x->why->at, &q);
  }
  free(c.msg); free(c.at);
  if (over) raise_crash();
  return how;
}
// 0: the code ended, and its value is at `out`. 1: it crashed. Everything else is what the code returned, and 2 means a value at `back`.
int64_t rt_catch(Caught *x) { return run_caught(x, 0); }
// The line that a crash prints without a `catch`
void rt_crash_print(Str *at, Str *msg) { fflush(stdout); fprintf(stderr, "%.*s: panic: %.*s\n", (int)at->n, at->p, (int)msg->n, msg->p); }

// ---- when the system asks the program to stop (SIGTERM, or SIGINT for Ctrl+C)

// Servers stop taking connections first, and finish their answers. Then all tasks end the next time they wait, and their cleanups run. `main` goes
// on after its server, or ends like the tasks if there is none.
enum { AFTER_SERVER = 1000000000 };  // what `main` still has after that
static const int64_t FOR_CLEANUPS = 3000000000;  // and what the cleanups have
static int stop_pipe[2] = {-1, -1}; static _Atomic int stop_signal;
static pthread_once_t stops_once = PTHREAD_ONCE_INIT;
typedef struct { int64_t id, finish; } Server;
static pthread_mutex_t server_lock = PTHREAD_MUTEX_INITIALIZER; static Server *servers; static int server_count, server_room;
static _Noreturn void stop_now(int sig) {
  signal(sig, SIG_DFL); sigset_t s; sigemptyset(&s); sigaddset(&s, sig); pthread_sigmask(SIG_UNBLOCK, &s, 0);
  kill(getpid(), sig); struct timespec t = {0, 100000000}; nanosleep(&t, 0); _exit(128 + sig);  // the first program of a container cannot end itself like that
}
static void stop_asked(int sig) { int e = errno; char b = sig; if (write(stop_pipe[1], &b, 1) < 0) {} errno = e; }
// Until the time is up, or no server is left. 1 if the system asked again.
static int stop_wait(int64_t ns, int for_servers) {
  for (int64_t end = rt_clock_mono() + ns, left; (left = end - rt_clock_mono()) > 0;) {
    if (for_servers) { pthread_mutex_lock(&server_lock); int n = server_count; pthread_mutex_unlock(&server_lock); if (!n) return 0; }
    struct pollfd p = {stop_pipe[0], POLLIN, 0}; char b = 0;
    if (poll(&p, 1, left / 1000000 >= 1000000000 ? 1000000000 : (int)(left / 1000000) + 1) > 0 && read(stop_pipe[0], &b, 1) == 1 && b) return 1;
  }
  return 0;
}
static void *stop_main(void *p) {
  (void)p; char b = 0; while (read(stop_pipe[0], &b, 1) != 1 || !b) {}
  int sig = b, again = 0; int64_t finish = 0;
  if (!cleanups && !server_count) stop_now(sig);
  pthread_mutex_lock(&server_lock); stop_signal = sig;
  int n = server_count; for (int i = 0; i < n; i++) { rt_net_close(servers[i].id, 1); if (servers[i].finish > finish) finish = servers[i].finish; }
  pthread_mutex_unlock(&server_lock);
  if (n) { again = stop_wait(finish, 1); if (!again) { end_all(1); again = stop_wait(AFTER_SERVER, 0); } }
  if (!again) { end_all(2); stop_wait(FOR_CLEANUPS, 0); }
  stop_now(sig);
}
static void stops_new(void) {
  pthread_t th; struct sigaction a = {0}, old; a.sa_handler = stop_asked; a.sa_flags = SA_RESTART; sigemptyset(&a.sa_mask);
  if (pipe_new(stop_pipe) || pthread_create(&th, 0, stop_main, 0)) return;  // then a signal ends the program at once
  pthread_detach(th);
  for (int i = 0; i < 2; i++) { int sig = i ? SIGINT : SIGTERM; if (!sigaction(sig, 0, &old) && old.sa_handler != SIG_IGN) sigaction(sig, &a, 0); }
}
static void stops_start(void) { pthread_once(&stops_once, stops_new); }
// What a program does first that has cleanups or a server, and one that ends the tasks of a scope
#ifdef WORKER
void rt_stoppable(void) {}
#else
void rt_stoppable(void) { if (!pipe_new(stop_fds[0]) && !pipe_new(stop_fds[1]) && stop_fds[1][1] < FD_SETSIZE) stoppable = 1; }
#endif
void rt_cancels(void) { cancels = 1; }
// A server that stops with the program. `finish` is how long its answers may take then.
void rt_serving(int64_t id, int64_t finish) {
  if (!stoppable) return;
  stops_start(); pthread_mutex_lock(&server_lock);
  if (server_count == server_room) { server_room = server_room ? 2 * server_room : 4; servers = realloc(servers, server_room * sizeof *servers); if (!servers) die_oom(); }
  servers[server_count++] = (Server){id, finish}; int now = stop_signal;
  pthread_mutex_unlock(&server_lock); if (now) rt_net_close(id, 1);
}
void rt_served(int64_t id) {
  pthread_mutex_lock(&server_lock); int i = 0; while (i < server_count && servers[i].id != id) i++;
  if (i < server_count) servers[i] = servers[--server_count];
  pthread_mutex_unlock(&server_lock); if (stop_signal && write(stop_pipe[1], "", 1) < 0) {}
}
#ifndef WORKER
extern int water_main(void);
static int run_main(void) {
  Base b = {0}; Here *h = here(); h->base_ = &b; h->last_ = 1;
  int r = _setjmp(b.at) ? 0 : water_main();
  fflush(stdout); if (!r && stop_signal) stop_now(stop_signal);
  return r;
}
#endif

int64_t rt_atomic_load(Chan **a) { return (*a)->word; }
int64_t rt_atomic_swap(Chan **a, int64_t v) { return atomic_exchange(&(*a)->word, v); }
int64_t rt_atomic_add(Chan **a, int64_t v) { return atomic_fetch_add(&(*a)->word, v); }
int64_t rt_atomic_cas(Chan **a, int64_t old, int64_t v) { return atomic_compare_exchange_strong(&(*a)->word, &old, v); }

// ---- tests: property inputs come from a recorded sequence of choices, and shrinking edits that sequence

enum { MAXC = 8192, PRINTED = 4000, MOST_LINES = 20 };
// What stands here is still needed after a test was stopped, so a worker has it in memory that the main process sees, too. `place` is the last
// one in the source that the test came to, and `phase` is TRYING until an input fails. `best` has the choices that made it, `best_n` of them.
// `solved` says that the test runs with the values from its proof.
typedef struct {
  const char *place; _Atomic int64_t test, began; int phase, order, solved, nchoice, best_n; int64_t printed_n, printed_all;
  uint64_t choice[MAXC], best[MAXC]; char printed[2 * PRINTED];
} Inside;
enum { TRYING, FOUND };
static Inside own_inside = {.test = -1}, *in = &own_inside;
// The code of a test says where it is.
void rt_test_at(const char *place) { in->place = place; }
static int pos_, replay; static uint64_t rng = 0x9E3779B97F4A7C15u;
static int verbose_args;
// `assume` in a test leaves out inputs. What the test does on its way out then does not count, such as a `mock` that
// misses a call. `order` says to sort the lists of numbers that are made up, and with 2 also to drop what is there twice.
enum { FINE, FAILED, SKIPPED };
static int lists;
void rt_assume(int64_t on) { here()->assuming_ = on; }
void rt_assumed(int64_t yes) { here()->assuming_ = 0; if (!yes) skipped = 1; }
// Outside of the test's own lines, a crash ends what runs. A task that no `catch` is around cannot end the test this way.
void rt_left_out(const char *pos) {
  const char *msg = catchable(here()) || catcher ? "`assume` leaves out this input" : "`assume` is false in a task. Write it before the task starts, or start the task in `orders`";
  rt_fail(pos, msg, strlen(msg));
}
static int64_t number_in(List *l, int64_t i, int64_t size, int64_t sign) {
  uint64_t v = 0; memcpy(&v, l->p + i * size, size); int off = 64 - 8 * size; return sign ? (int64_t)(v << off) >> off : (int64_t)v;
}
void rt_gen_order(List *l, int64_t size, int64_t sign) {
  if (l->n > 1) lists = 1;
  if (!in->order) return;
  int64_t kept = 0;
  for (int64_t i = 0; i < l->n; i++) {
    int64_t x = number_in(l, i, size, sign), k = kept, y = 0;
    for (; k > 0; k--) { y = number_in(l, k - 1, size, sign); if (sign ? y <= x : (uint64_t)y <= (uint64_t)x) break; }
    if (in->order == 2 && k > 0 && y == x) continue;
    memmove(l->p + (k + 1) * size, l->p + k * size, (kept - k) * size); memcpy(l->p + k * size, &x, size); kept++;
  }
  l->n = kept;
}
static uint64_t rnd(void) { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; return rng; }
static uint64_t draw(uint64_t fresh) {
  if (pos_ >= MAXC) return 0;
  if (replay) return pos_ < in->nchoice ? in->choice[pos_++] : (pos_++, 0);
  in->choice[pos_++] = fresh; in->nchoice = pos_; return fresh;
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
  char b[4096]; int n = 0; int64_t more;
  // The values from a proof have any bytes, each as a choice above 1.
  while (n < 4000 && (more = draw(rnd() % 8 ? 1 : 0))) { if (in->solved && more > 1) b[n++] = more - 2; else n += utf8(rt_gen_char(), b + n); }
  Str s = {b, n, 0}; rt_str_copy(o, &s);
}
int64_t rt_gen_verbose(void) { return verbose_args; }
// After the values. With ONLY_ARGS, that is all, because the test itself would not end.
enum { ONLY_ARGS = 2 };
void rt_gen_shown(void) { if (verbose_args == ONLY_ARGS) longjmp(*catcher, 1); }

// What `@proof` in front of a test found out: whether it is proven, whether it has to fail with the values, and whether it fails without a proof;
// why it is not proven; and the choices that make the values with which it is false.
enum { PROVEN = 1, SURE = 2, STRICT = 4 };
// How a test ended with the values from its proof
enum { BAD = 1, GOOD = 2 };
typedef struct { int64_t state; const char *why; int64_t n; uint64_t values[]; } Proof;
typedef struct { const char *name; void (*fn)(void); int64_t kind; Proof *proof; const char *fakes; int64_t limit; } Test;  // 0, 1 for a property test, 2 for a live one. `limit` is how long it may take, in nanoseconds.
// Whether the solver has shown that every `invariant` at the start of a loop holds in the test that runs. Then those that can take long do not run.
static int proven_;
int rt_proven(void) { return proven_; }
// What the test printed to its own fakes, for the case that it fails: the end of it, if it is long
static pthread_mutex_t printed_lock = PTHREAD_MUTEX_INITIALIZER;
void rt_test_printed(Str *s) {
  pthread_mutex_lock(&printed_lock); int64_t n = s->n < PRINTED ? s->n : PRINTED;
  if (in->printed_n + n > 2 * PRINTED) { memmove(in->printed, in->printed + in->printed_n - PRINTED, PRINTED); in->printed_n = PRINTED; }
  memcpy(in->printed + in->printed_n, s->p + s->n - n, n); in->printed_n += n; in->printed_all += s->n;
  pthread_mutex_unlock(&printed_lock);
}
static void show_printed(void) {
  if (!in->printed_n) return;
  int64_t at = in->printed_n > PRINTED ? in->printed_n - PRINTED : 0;
  if (in->printed_all > in->printed_n - at) while (at < in->printed_n && in->printed[at++] != '\n') {}
  int lines = 0; for (int64_t i = in->printed_n - 1; i > at; i--) if (in->printed[i - 1] == '\n' && ++lines == MOST_LINES) at = i;
  printf("      it printed%s:\n", in->printed_all > in->printed_n - at ? ", at the end" : "");
  while (at < in->printed_n) {
    char *end = memchr(in->printed + at, '\n', in->printed_n - at); int64_t n = (end ? end : in->printed + in->printed_n) - in->printed - at;
    printf("        %.*s\n", (int)n, in->printed + at); at += n + 1;
  }
}
static int run_once(Test *t) {
  jmp_buf j; pos_ = 0; in->printed_n = in->printed_all = 0; skipped = lists = here()->assuming_ = 0;
  if (setjmp(j)) { Here *h = here(); int left_out = h->assuming_ || skipped; memset(h, 0, offsetof(Here, runner_)); return left_out ? SKIPPED : FAILED; }
  catcher = &j; t->fn(); catcher = 0; return skipped ? SKIPPED : FINE;
}
static int try_choices(Test *t, uint64_t *c, int n) {
  if (n) memcpy(in->choice, c, n * sizeof *c);
  in->nchoice = n; replay = 1; return run_once(t) == FAILED;
}
static void shrink(Test *t) {
  static uint64_t c[MAXC]; int n = in->nchoice, budget = 4000, again = 1;
  memcpy(in->best, in->choice, n * sizeof *in->best); in->best_n = n; in->phase = FOUND;
  while (again && budget > 0) {
    again = 0;
    for (int w = 8; w > 0; w /= 2)
      for (int i = n - w; i >= 0 && budget > 0; i--, budget--) {
        if (i + w > n) continue;
        memcpy(c, in->best, i * sizeof *c); memcpy(c + i, in->best + i + w, (n - i - w) * sizeof *c);
        if (try_choices(t, c, n - w)) { n -= w; memcpy(in->best, c, n * sizeof *c); in->best_n = n; again = 1; }
      }
    for (int i = 0; i < n && budget > 0; i++)
      for (uint64_t bit = 0; bit < 2; bit++) {  // integers keep their sign in the low bit, so bisect each sign alone
        uint64_t lo = 0, hi = in->best[i] >> 1;
        while (budget-- > 0) {
          uint64_t mid = lo + (hi - lo) / 2, v = mid << 1 | bit;
          if (v < in->best[i]) {
            memcpy(c, in->best, n * sizeof *c); c[i] = v;
            if (try_choices(t, c, n)) { in->best[i] = v; hi = mid; again = 1; } else lo = mid + 1;
          } else lo = mid + 1;
          if (lo > hi || (lo == hi && (hi << 1 | bit) >= in->best[i])) break;
        }
      }
  }
  in->nchoice = n;
}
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
  char *b = mem_new(a->n + 4), *w = b; if (!b) die_oom();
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

// ---- compile-time programs: the compiler talks to them over stdin and the original stdout

// What is left of the environment while building, for this program and those it starts. The rest may be secret, such as the token of a
// service, and a macro may come from somebody else.
static const char *const HARMLESS[] = {"PATH", "HOME", "USER", "LOGNAME", "PWD", "TMPDIR", "TZ", "LANG", "LANGUAGE", "CC", "CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "LD_LIBRARY_PATH",
  "PKG_CONFIG_PATH", "SDKROOT", "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET", 0};
static void keep_little(void) {
  char **to = environ;
  for (char **v = environ; *v; v++) {
    size_t n = strcspn(*v, "="); int keep = !strncmp(*v, "LC_", 3);
    for (const char *const *k = HARMLESS; *k && !keep; k++) keep = strlen(*k) == n && !strncmp(*v, *k, n);
    // The system shows other programs the bytes where they are, so these have to go, too.
    if (keep) *to++ = *v; else for (volatile char *c = *v; *c; c++) *c = 0;
  }
  *to = 0;
}
static void ct_start(void) { keep_little(); ct_fd = dup(1); dup2(2, 1); }
static void ct_send(void) {
  uint32_t n = sn; size_t k = 0;
  if (write(ct_fd, &n, 4) != 4) exit(1);
  while (k < sn) { ssize_t w = write(ct_fd, sb + k, sn - k); if (w <= 0) exit(1); k += w; }
}
static void ct_error(uint32_t f, uint32_t l, uint32_t c, const char *a, const char *b, int64_t n) {
  static char m[4200]; int k = snprintf(m, sizeof m, "%s%.*s", a, (int)(n > 4000 ? 4000 : n), b);
  sn = 0; w32(1); w32(f); w32(l); w32(c); put(m, k); ct_send(); fflush(stdout); _exit(0);
}
static void ct_fail(const char *pos, const char *msg, int64_t n) {
  char b[600]; snprintf(b, sizeof b, "%s: ", pos); ct_error(call_file, call_line, call_col, b, msg, n);
}
void rt_ast_error(Ast *a, Str *msg) { if (!ct_fd) rt_fail("macro", msg->p, msg->n); ct_error(a->file, a->line, a->col, "", msg->p, msg->n); }
// At a byte of the text that `rt_ast_text` gives. Columns count characters.
void rt_ast_error_at(const char *pos, Ast *a, Str *msg, int64_t at) {
  a = one(a); if (a->kind >= PARENS) ast_fail(pos, "`at` needs a tree with a text");
  Str t; rt_ast_text(&t, pos, a); if (at < 0 || at > t.n) rt_oob(pos, at, t.n);
  if (!ct_fd || a->from == MADE) rt_ast_error(a, msg);
  int lit = a->kind == STR || a->kind == CHR; uint32_t col = a->col + (lit && a->from == AS_IS);
  const char *p = a->text + lit;
  for (int64_t i = 0; i < at;) {
    if (!lit || *p != '\\') {
      if (a->kind == STR && (*p == '{' || *p == '}') && p[1] == *p) { p++; col++; }
      col += (*p++ & 0xc0) != 0x80; i++; continue;
    }
    // An escape stands for one byte, or for the bytes of one character.
    const char *from = p++; char c = *p++;
    if (c == 'x') hexval(&p, 2), i++; else if (c == 'u') { char b[8]; p++; i += utf8(hexval(&p, 6), b); p++; } else i++;
    col += a->from == PIECE ? 1 : p - from;
  }
  ct_error(a->file, a->line, col, "", msg->p, msg->n);
}
static int read_all(char *p, size_t n) { while (n) { ssize_t k = read(0, p, n); if (k <= 0) return 0; p += k; n -= k; } return 1; }
static char *read_message(uint32_t *n) {
  if (!read_all((char *)n, 4)) return 0;
  char *b = malloc(*n + 1); if (!b) die_oom();
  if (!read_all(b, *n)) exit(1);
  return b;
}
// Sends a tree to the compiler, which answers with another one. If it cannot, it stops this program.
static char *ct_ask(uint32_t what, Ast *a) {
  sn = 0; w32(what); encode(a); ct_send(); uint32_t n; char *b = read_message(&n); if (!b) exit(1);
  return b;
}
static void read_types(char **p, Ast *a) {
  uint32_t n = u32(p); Ast **t = calloc(n + 1, sizeof *t); if (!t) die_oom();
  for (uint32_t i = 0; i < n; i++) t[i] = decode(p);
  decode_types(p, t, a); free(t);
}
Ast *rt_ast_expand(Ast *a) {
  if (!ct_fd) rt_fail("macro", "`Ast.expand` only works in a macro", 34);
  char *b = ct_ask(2, a), *p = b; a = decode(&p); free(b); return a;
}
// The item that a name stands for, with its types, or 0
Ast *rt_ast_resolve(Ast *a) {
  if (!ct_fd) rt_fail("macro", "`Ast.resolve` only works in a macro", 35);
  char *b = ct_ask(3, a), *p = b; a = 0;
  if (u32(&p)) { a = decode(&p); read_types(&p, a); }
  free(b); return a;
}
// The folder where the paths of a macro start
void rt_start_in(Str *dir) {
  static int done; if (done) return;
  done = 1; if (!dir->n) return;
  char *c = cstr(dir); if (chdir(c)) { fprintf(stderr, "cannot enter %s\n", c); exit(1); }
  free(c);
}
int rt_macro_serve(void **fns) {
  ct_start(); uint32_t len; char *b;
  while ((b = read_message(&len))) {
    char *p = b;
    uint32_t k = u32(&p); mark_ = u32(&p); call_mark = u32(&p); call_file = u32(&p); call_line = u32(&p); call_col = u32(&p);
    uint32_t n = u32(&p); Ast *a[8] = {0};
    for (uint32_t i = 0; i < n; i++) a[i] = decode(&p);
    if (p < b + len) read_types(&p, a[n - 1]);
    Ast *r = ((Ast * (*)(Ast *, Ast *, Ast *, Ast *, Ast *, Ast *, Ast *, Ast *)) fns[k])(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]);
    if (r->kind != BLOCK) { Ast *g = as_group(r); r = wrap(BLOCK, g); }
    sn = 0; w32(0); encode(r); ct_send(); free(b);
  }
  return 0;
}
// ---- C interop

void rt_show_ptr(void *p) { char b[32]; put(b, p ? snprintf(b, sizeof b, "CPtr(%p)", p) : snprintf(b, sizeof b, "CPtr.null()")); }
typedef struct CText { struct CText *next; char s[]; } CText;
char *rt_c_str(CText **pool, const char *pos, Str *s) {
  static const char m[] = "a string for C cannot contain \"\\0\"";
  if (memchr(s->p, 0, s->n)) rt_fail(pos, m, sizeof m - 1);
  CText *c = mem_new(sizeof *c + s->n + 1); if (!c) die_oom();
  memcpy(c->s, s->p, s->n); c->s[s->n] = 0; c->next = *pool; *pool = c; return c->s;
}
void rt_c_free(CText **pool) { for (CText *c = *pool; c;) { CText *n = c->next; mem_free(c); c = n; } *pool = 0; }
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
// ---- SHA-256 and SHA-512 with the instructions of the processor

#if defined(__aarch64__) && defined(__clang__)
#include <arm_acle.h>
#include <arm_neon.h>
#ifdef __linux__
#include <sys/auxv.h>
static int sha256_known(void) { return getauxval(AT_HWCAP) >> 6 & 1; }
static int sha512_known(void) { return getauxval(AT_HWCAP) >> 21 & 1; }
static int crc32_known(void) { return getauxval(AT_HWCAP) >> 7 & 1; }
#elif defined(__APPLE__)
#include <sys/sysctl.h>
static int sha256_known(void) { return 1; }
static int sha512_known(void) { int v = 0; size_t n = sizeof v; return sysctlbyname("hw.optional.arm.FEAT_SHA512", &v, &n, 0, 0) == 0 && v != 0; }
static int crc32_known(void) { int v = 0; size_t n = sizeof v; return sysctlbyname("hw.optional.armv8_crc32", &v, &n, 0, 0) == 0 && v != 0; }
#else
static int sha256_known(void) { return 1; }
static int sha512_known(void) { return 0; }
static int crc32_known(void) { return 0; }
#endif
__attribute__((target("crc"))) static uint32_t crc32_hw(uint32_t sum, const uint8_t *p, int64_t n) {
  uint32_t c = ~sum;
  while (n >= 32) {
    uint64_t a, b, d, e;
    memcpy(&a, p, 8); memcpy(&b, p + 8, 8); memcpy(&d, p + 16, 8); memcpy(&e, p + 24, 8);
    c = __crc32d(c, a); c = __crc32d(c, b); c = __crc32d(c, d); c = __crc32d(c, e);
    p += 32; n -= 32;
  }
  while (n >= 8) { uint64_t v; memcpy(&v, p, 8); c = __crc32d(c, v); p += 8; n -= 8; }
  while (n >= 4) { uint32_t v; memcpy(&v, p, 4); c = __crc32w(c, v); p += 4; n -= 4; }
  while (n--) c = __crc32b(c, *p++);
  return ~c;
}
__attribute__((target("sha2"))) static void sha256_block(uint32_t *h, const uint8_t *p, const uint32_t *k) {
  uint32x4_t a = vld1q_u32(h), e = vld1q_u32(h + 4), a0 = a, e0 = e, w[4];
  for (int i = 0; i < 4; i++) w[i] = vreinterpretq_u32_u8(vrev32q_u8(vld1q_u8(p + 16 * i)));
  for (int i = 0; i < 16; i++) {
    uint32x4_t x = vaddq_u32(w[i & 3], vld1q_u32(k + 4 * i)), old = a;
    if (i < 12) w[i & 3] = vsha256su1q_u32(vsha256su0q_u32(w[i & 3], w[(i + 1) & 3]), w[(i + 2) & 3], w[(i + 3) & 3]);
    a = vsha256hq_u32(a, e, x); e = vsha256h2q_u32(e, old, x);
  }
  vst1q_u32(h, vaddq_u32(a, a0)); vst1q_u32(h + 4, vaddq_u32(e, e0));
}
__attribute__((target("sha3"))) static void sha512_blocks(uint64_t *h, const uint8_t *p, int64_t n, const uint64_t *k) {
  uint64x2_t ab = vld1q_u64(h), cd = vld1q_u64(h + 2), ef = vld1q_u64(h + 4), gh = vld1q_u64(h + 6);
  for (; n >= 128; n -= 128, p += 128) {
    uint64x2_t ab0 = ab, cd0 = cd, ef0 = ef, gh0 = gh, w[8];
#pragma clang loop unroll(full)
    for (int i = 0; i < 8; i++) w[i] = vreinterpretq_u64_u8(vrev64q_u8(vld1q_u8(p + 16 * i)));
#pragma clang loop unroll(full)
    for (int i = 0; i < 40; i++) {
      int j = i & 7;
      uint64x2_t wk = vaddq_u64(w[j], vld1q_u64(k + 2 * i));
      if (i < 32) w[j] = vsha512su1q_u64(vsha512su0q_u64(w[j], w[(j + 1) & 7]), w[(j + 7) & 7], vextq_u64(w[(j + 4) & 7], w[(j + 5) & 7], 1));
      uint64x2_t t1 = vsha512hq_u64(vaddq_u64(gh, vextq_u64(wk, wk, 1)), vextq_u64(ef, gh, 1), vextq_u64(cd, ef, 1));
      uint64x2_t a1 = vsha512h2q_u64(t1, cd, ab);
      gh = ef; ef = vaddq_u64(cd, t1); cd = ab; ab = a1;
    }
    ab = vaddq_u64(ab, ab0); cd = vaddq_u64(cd, cd0); ef = vaddq_u64(ef, ef0); gh = vaddq_u64(gh, gh0);
  }
  vst1q_u64(h, ab); vst1q_u64(h + 2, cd); vst1q_u64(h + 4, ef); vst1q_u64(h + 6, gh);
}
#elif defined(__x86_64__)
#include <immintrin.h>
static int sha512_known(void) { return 0; }
static void sha512_blocks(uint64_t *h, const uint8_t *p, int64_t n, const uint64_t *k) { (void)h; (void)p; (void)n; (void)k; }
static int crc32_known(void) { unsigned a, b, c, d; return __get_cpuid(1, &a, &b, &c, &d) && c >> 1 & 1 && c >> 19 & 1; }  // PCLMULQDQ and SSE4.1
// What `x` becomes when the 16 bytes `next` follow it. `k` says how many bytes that leaps over.
__attribute__((target("pclmul,sse4.1"))) static inline __m128i crc32_fold(__m128i x, __m128i k, __m128i next) {
  return _mm_xor_si128(_mm_xor_si128(_mm_clmulepi64_si128(x, k, 0), _mm_clmulepi64_si128(x, k, 17)), next);
}
// As in "Fast CRC Computation for Generic Polynomials Using PCLMULQDQ Instruction" by Intel: four rows of 16 bytes at once, which become one
// row, and then a sum of 32 bits. Fewer than 16 bytes are left for the end.
__attribute__((target("pclmul,sse4.1"))) static uint32_t crc32_hw(uint32_t sum, const uint8_t *p, int64_t n) {
  uint32_t c = ~sum;
  if (n >= 64) {
#define AT(i) _mm_loadu_si128((const __m128i *)(p + 16 * (i)))
    __m128i x[4] = {_mm_xor_si128(AT(0), _mm_cvtsi32_si128(c)), AT(1), AT(2), AT(3)}, low = _mm_setr_epi32(-1, 0, -1, 0);
    __m128i far = _mm_set_epi64x(0x1c6e41596, 0x154442bd4), near = _mm_set_epi64x(0xccaa009e, 0x1751997d0), poly = _mm_set_epi64x(0x1f7011641, 0x1db710641);
    for (p += 64, n -= 64; n >= 64; p += 64, n -= 64) for (int i = 0; i < 4; i++) x[i] = crc32_fold(x[i], far, AT(i));
    __m128i y = crc32_fold(crc32_fold(crc32_fold(x[0], near, x[1]), near, x[2]), near, x[3]);
    for (; n >= 16; p += 16, n -= 16) y = crc32_fold(y, near, AT(0));
#undef AT
    y = _mm_xor_si128(_mm_srli_si128(y, 8), _mm_clmulepi64_si128(y, near, 16));
    y = _mm_xor_si128(_mm_srli_si128(y, 4), _mm_clmulepi64_si128(_mm_and_si128(y, low), _mm_cvtsi64_si128(0x163cd6124), 0));
    __m128i z = _mm_clmulepi64_si128(_mm_and_si128(y, low), poly, 16);
    c = _mm_extract_epi32(_mm_xor_si128(y, _mm_clmulepi64_si128(_mm_and_si128(z, low), poly, 0)), 1);
  }
  while (n--) { c ^= *p++; for (int i = 0; i < 8; i++) c = c >> 1 ^ (c & 1 ? 0xedb88320 : 0); }
  return ~c;
}
static int sha256_known(void) {
  unsigned a, b, c, d;
  if (!__get_cpuid(1, &a, &b, &c, &d) || !(c >> 9 & 1) || !(c >> 19 & 1)) return 0;  // SSSE3 and SSE4.1
  return __get_cpuid_count(7, 0, &a, &b, &c, &d) && b >> 29 & 1;
}
__attribute__((target("sha,sse4.1"))) static void sha256_block(uint32_t *h, const uint8_t *p, const uint32_t *k) {
  const __m128i turn = _mm_set_epi64x(0x0c0d0e0f08090a0b, 0x0405060700010203);
  __m128i w[4], x = _mm_shuffle_epi32(_mm_loadu_si128((__m128i *)h), 0xb1), y = _mm_shuffle_epi32(_mm_loadu_si128((__m128i *)(h + 4)), 0x1b);
  // The instructions want the hash as a, b, e, f and c, d, g, h.
  __m128i a = _mm_alignr_epi8(x, y, 8), c = _mm_blend_epi16(y, x, 0xf0), a0 = a, c0 = c;
  for (int i = 0; i < 4; i++) w[i] = _mm_shuffle_epi8(_mm_loadu_si128((__m128i *)(p + 16 * i)), turn);
  for (int i = 0; i < 16; i++) {
    __m128i last = w[(i + 3) & 3], t = _mm_add_epi32(w[i & 3], _mm_loadu_si128((__m128i *)(k + 4 * i)));
    if (i < 12) w[i & 3] = _mm_sha256msg2_epu32(_mm_add_epi32(_mm_sha256msg1_epu32(w[i & 3], w[(i + 1) & 3]), _mm_alignr_epi8(last, w[(i + 2) & 3], 4)), last);
    c = _mm_sha256rnds2_epu32(c, a, t); a = _mm_sha256rnds2_epu32(a, c, _mm_shuffle_epi32(t, 0x0e));
  }
  x = _mm_shuffle_epi32(_mm_add_epi32(a, a0), 0x1b); y = _mm_shuffle_epi32(_mm_add_epi32(c, c0), 0xb1);
  _mm_storeu_si128((__m128i *)h, _mm_blend_epi16(x, y, 0xf0)); _mm_storeu_si128((__m128i *)(h + 4), _mm_alignr_epi8(y, x, 8));
}
#else
static int sha256_known(void) { return 0; }
static void sha256_block(uint32_t *h, const uint8_t *p, const uint32_t *k) {}
static int sha512_known(void) { return 0; }
static void sha512_blocks(uint64_t *h, const uint8_t *p, int64_t n, const uint64_t *k) {}
static int crc32_known(void) { return 0; }
static uint32_t crc32_hw(uint32_t sum, const uint8_t *p, int64_t n) { (void)sum; (void)p; (void)n; return 0; }
#endif
// Adds the first 64 bytes of `s` to the hash. 0 if this processor has no instructions for it, or if there are fewer bytes; then `std.crypto`
// computes it, or stops the program.
int64_t rt_sha256(uint32_t *h, Str *s, uint32_t *k) {
  static _Atomic int known;  // 1 no, 2 yes
  int x = atomic_load_explicit(&known, memory_order_relaxed);
  if (!x) atomic_store_explicit(&known, x = 1 + sha256_known(), memory_order_relaxed);
  if (x == 1 || s->n < 64) return 0;
  sha256_block(h, (const uint8_t *)s->p, k); return 1;
}
// The same for SHA-512, but for all whole blocks of 128 bytes in `s`. Gives how many bytes that was.
int64_t rt_sha512(uint64_t *h, Str *s, uint64_t *k) {
  static _Atomic int known;  // 1 no, 2 yes
  int x = atomic_load_explicit(&known, memory_order_relaxed);
  if (!x) atomic_store_explicit(&known, x = 1 + sha512_known(), memory_order_relaxed);
  if (x == 1 || s->n < 128) return 0;
  int64_t used = s->n & ~(int64_t)127;
  sha512_blocks(h, (const uint8_t *)s->p, used, k); return used;
}
// Updates an IEEE CRC-32 with the bytes of `s` (a `Str` or `[U8]`). -1 if the processor has no instructions for it.
int64_t rt_crc32(int64_t sum, void *s) {
  static _Atomic int known;  // 1 no, 2 yes
  int x = atomic_load_explicit(&known, memory_order_relaxed);
  if (!x) atomic_store_explicit(&known, x = 1 + crc32_known(), memory_order_relaxed);
  if (x == 1) return -1;
  struct { char *p; int64_t n; } *v = s;
  return (int64_t)crc32_hw((uint32_t)sum, (const uint8_t *)v->p, v->n);
}
void rt_str_append_bytes(Str *s, List *l) {
  if (!l->n) return;
  Piece a = {l->p, l->n};
  rt_str_add(s, &a, 1);
}
void rt_bytes_text(Str *o, List *l) { Str s = {l->p, l->n, 0}; rt_str_copy(o, &s); }
void rt_ffi_text(char *p, Str *o) { Str s = {p, strlen(p), 0}; rt_str_copy(o, &s); }
void rt_ffi_bytes(char *p, int64_t n, List *o) { List l = {p, n, 0}; rt_list_dup(o, &l, 1); }

void rt_dump(void *p, int64_t n) { put(p, n); }
void rt_dump_int(int64_t v) { put((char *)&v, 8); }

// ---- values from another program, which may be any bytes

// `took_room` is how much memory lists may still take: a few bytes can stand for many large elements.
void rt_take_from(Str *s, int64_t room) { here()->took_from_ = s->p; here()->took_left_ = s->n; here()->took_room_ = room; here()->took_ok_ = 1; here()->took_depth_ = 0; }
// Whether the bytes were a value, with nothing after it
int64_t rt_take_ok(void) { return here()->took_ok_ && !here()->took_left_; }
void rt_take(void *d, int64_t n) {
  if (!here()->took_ok_ || n > here()->took_left_) { here()->took_ok_ = 0; memset(d, 0, n); return; }
  memcpy(d, here()->took_from_, n); here()->took_from_ += n; here()->took_left_ -= n;
}
int64_t rt_take_below(int64_t size, int64_t n) {
  uint64_t v = 0; rt_take(&v, size);
  if (v >= (uint64_t)n) { here()->took_ok_ = 0; return 0; }
  return v;
}
int64_t rt_take_char(void) {
  int64_t c = rt_take_below(4, 0x110000);
  if (c >= 0xd800 && c < 0xe000) { here()->took_ok_ = 0; return 0; }
  return c;
}
static int64_t take_len(void) {
  int64_t n; rt_take(&n, 8);
  if (n < 0 || n > here()->took_left_) { here()->took_ok_ = 0; return 0; }
  return n;
}
void rt_take_str(Str *o) { int64_t n = take_len(); Str r = new_str(n); rt_take(r.p, n); *o = r; }
// An empty list with `n` elements of zeros to fill. `rt_take_up` ends it.
void rt_take_list(List *l, int64_t size) {
  int64_t n = take_len();
  if (++here()->took_depth_ > 1000 || (size && n > here()->took_room_ / size)) { here()->took_ok_ = 0; n = 0; }
  here()->took_room_ -= n * size;
  List r = {0};
  if (n) grow(&r, n, size);
  if (n) memset(r.p, 0, n * size);
  r.n = n; *l = r;
}
void rt_take_up(void) { here()->took_depth_--; }
void rt_ct_begin(void) { sn = 0; w32(0); }
void rt_ct_end(void) { ct_send(); }
int rt_consts_serve(void (**fns)(void), int64_t n) {
  ct_start();
  for (int64_t i = 0; i < n; i++) { call_line = i; fns[i](); }
  return 0;
}

// ---- the lockdown

// Asks the system to hold the whole program, C code included, to what `main` takes. `rules` has entries that end in a zero byte, and an
// empty one at the end. The first character says what is allowed: `R` reading all files, `W` changing all files, `N` all of the network,
// `X` starting any program, `F` making copies of itself, `C` that there is C code, `B` that this is a part of a build, `r` and `w` the files of one rule, `x` one program, `c` and `l` connecting to
// a port and listening on it, where `*` is every port.
static int lock_building;
static void lock_failed(const char *what) {
  fflush(stdout);
  fprintf(stderr, lock_building ? "this system has no sandbox for macros and `comptime` code: %s: %s\n`--no-sandbox` runs them without one\n"
    : "this system cannot hold the program to its capabilities: %s: %s\n`water build --no-lockdown` makes a program that starts without that\n", what, strerror(errno));
  _exit(1);
}
static int allows(const char *rules, char kind) { for (; *rules; rules += strlen(rules) + 1) if (*rules == kind) return 1; return 0; }
// The folder of a rule for the system, which knows no patterns: the one in front of the first `*`, or the one with the file. If it is not there yet, the
// nearest one around it.
static char *lock_folder(const char *rule) {
  char *p = strdup(rule), *star = strchr(p, '*'), *end; if (!p) die_oom();
  if (star) *star = 0;
  end = strrchr(p, '/');
  // For a file in the top folder, all files would be too much.
  if (end == p) { if (!star) return p; end[1] = 0; return p; }
  if (end) *end = 0; else strcpy(p, ".");
  struct stat st;
  while (stat(p, &st) || !S_ISDIR(st.st_mode)) {
    end = strrchr(p, '/');
    if (!end) { strcpy(p, "."); break; }
    if (end == p) { p[1] = 0; break; }
    *end = 0;
  }
  return p;
}
// What to open for reading for one rule. A file or folder that a rule without `*` names is opened alone, so C code and programs that it starts do
// not see what is next to it. Linux keeps the file itself, and not its name: if another one takes its place, the program can no longer read it.
// So this is only for programs with such code, and not for a file that the program may replace itself. A link needs its folder.
static char *lock_read(const char *rules, const char *rule) {
  char *folder = lock_folder(rule); struct stat st;
  if (strchr(rule, '*') || lstat(rule, &st) || S_ISLNK(st.st_mode)) return folder;
  if (allows(rules, 'W') || !(allows(rules, 'C') || allows(rules, 'x') || allows(rules, 'X'))) return folder;
  char *real = realpath(folder, 0); int replaces = !real;
  for (const char *r = rules; *r && !replaces; r += strlen(r) + 1) {
    if (*r != 'w') continue;
    char *w = lock_folder(r + 1), *to = realpath(w, 0); size_t n = to ? strlen(to) : 0;
    replaces = !to || n == 1 || (!strncmp(real, to, n) && (!real[n] || real[n] == '/'));
    free(w); free(to);
  }
  free(real);
  if (replaces) return folder;
  free(folder); char *p = strdup(rule); if (!p) die_oom();
  return p;
}
// `/proc/self` is only this program. Those that it starts do not see theirs, because then they would see those of all others.
static const char *const BASIC[] = {"/etc/localtime", "/usr/share/zoneinfo", "/usr/lib/locale", "/usr/share/locale", "/proc/self", "/sys/devices/system/cpu", 0};
static const char *const DEVICES[] = {"/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom", "/dev/tty", 0};
#ifdef __linux__
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <sys/prctl.h>
// Old headers do not have these.
struct ll_ruleset { uint64_t fs, net, scoped; };
struct ll_path { uint64_t allowed; int32_t fd; } __attribute__((packed));
struct ll_port { uint64_t allowed, port; };
enum { LL_EXEC = 1, LL_READ = 4 | 8, LL_TRUNCATE = 1 << 14, LL_IOCTL = 1 << 15, LL_WRITE = 2 | 0x3ff0 | LL_TRUNCATE, LL_FILE = 1 | 2 | 4 | LL_TRUNCATE | LL_IOCTL };
static uint64_t ll_known; static int ll_fd = -1;
static void lock_path(const char *path, uint64_t rights) {
  struct ll_path r = {rights & ll_known, open(path, O_PATH | O_CLOEXEC)}; struct stat st;
  if (r.fd < 0) return;
  if (!fstat(r.fd, &st) && !S_ISDIR(st.st_mode)) r.allowed &= LL_FILE;
  if (r.allowed && syscall(445, ll_fd, 1, &r, 0)) lock_failed(path);
  close(r.fd);
}
static void lock_paths(const char *const *ps, uint64_t rights) { for (; *ps; ps++) lock_path(*ps, rights); }
static void lock_files(const char *rules) {
  int all_r = allows(rules, 'R'), all_w = allows(rules, 'W'), net = allows(rules, 'N'), run = allows(rules, 'X') || allows(rules, 'x');
  int some_net = allows(rules, 'c') || allows(rules, 'l');
  long abi = syscall(444, 0, 0, 1);
  if (abi < 1) { if (all_r && all_w) return; lock_failed("Landlock"); }
  static const uint64_t known[] = {0, 0x1fff, 0x3fff, 0x7fff, 0x7fff, 0xffff};
  ll_known = known[abi > 5 ? 5 : abi];
  struct ll_ruleset set = {all_r && all_w ? 0 : ll_known, 0, abi >= 6 ? 3 : 0};
  if (abi >= 4 && some_net && !net) {
    // `*` allows every port, so there is nothing to hold.
    set.net = 3;
    for (const char *r = rules; *r; r += strlen(r) + 1) if ((*r == 'c' || *r == 'l') && r[1] == '*') set.net &= ~(uint64_t)(*r == 'l' ? 1 : 2);
  }
  if (net) set.scoped &= ~(uint64_t)1;
  if (!set.fs && !set.net && !set.scoped) return;
  ll_fd = syscall(444, &set, abi >= 6 ? 24 : abi >= 4 ? 16 : 8, 0);
  if (ll_fd < 0) lock_failed("Landlock");
  if (set.fs) {
    lock_paths(DEVICES, LL_READ | LL_WRITE | LL_IOCTL);
    lock_paths(BASIC, LL_READ);
    if (all_r) lock_path("/", LL_READ | LL_EXEC);
    if (all_w) lock_path("/", LL_WRITE | LL_IOCTL);
    // The two files may be links to somewhere else.
    if (net || some_net) lock_paths((const char *const[]){"/etc", "/etc/resolv.conf", "/etc/hosts", "/run/systemd/resolve", "/usr/share/ca-certificates", "/usr/local/share/ca-certificates", "/var/lib/ca-certificates", 0}, LL_READ);
    // Where whoever starts the program says that the certificates are
    if (net || some_net) for (int i = 0; i < 2; i++) { const char *p = getenv(i ? "SSL_CERT_DIR" : "SSL_CERT_FILE"); if (p) lock_path(p, LL_READ); }
    // The name service and C libraries load more libraries while they work.
    if (net || some_net || run || allows(rules, 'C')) lock_paths((const char *const[]){"/lib", "/lib64", "/usr/lib", "/usr/lib64", "/usr/local/lib", "/etc/ld.so.cache", 0}, LL_READ | LL_EXEC);
    if (run) {
      lock_paths((const char *const[]){"/usr", "/bin", "/sbin", "/opt", "/nix", "/snap", 0}, LL_READ | LL_EXEC);
      lock_paths((const char *const[]){"/etc", "/sys", "/run", 0}, LL_READ);
      lock_paths((const char *const[]){"/proc/cpuinfo", "/proc/filesystems", "/proc/loadavg", "/proc/meminfo", "/proc/stat", "/proc/sys", "/proc/uptime", "/proc/version", 0}, LL_READ);
      lock_path("/dev", LL_READ | LL_WRITE | LL_IOCTL);
      if (allows(rules, 'X')) lock_path("/", LL_EXEC);
      char *dirs = strdup(getenv("PATH") ? getenv("PATH") : ""), *save = 0; if (!dirs) die_oom();
      for (char *d = strtok_r(dirs, ":", &save); d; d = strtok_r(0, ":", &save)) lock_path(d, LL_READ | LL_EXEC);
      free(dirs);
    }
  }
  if (set.net) { struct ll_port dns = {2 & set.net, 53}; if (dns.allowed && syscall(445, ll_fd, 2, &dns, 0)) lock_failed("Landlock"); }
  for (const char *r = rules; *r; r += strlen(r) + 1) {
    if (set.fs && (*r == 'r' || *r == 'w')) { char *p = *r == 'r' ? lock_read(rules, r + 1) : lock_folder(r + 1); lock_path(p, *r == 'r' ? LL_READ : LL_WRITE); free(p); }
    if (set.fs && *r == 'x' && strchr(r, '/')) lock_path(r + 1, LL_READ | LL_EXEC);
    if (set.net && (*r == 'c' || *r == 'l') && r[1] != '*') {
      struct ll_port n = {(*r == 'l' ? 1 : 2) & set.net, atoi(r + 1)};
      if (n.allowed && syscall(445, ll_fd, 2, &n, 0)) lock_failed("Landlock");
    }
  }
  if (syscall(446, ll_fd, 0)) lock_failed("Landlock");
  close(ll_fd);
}
#if defined(__x86_64__)
#define LOCK_ARCH AUDIT_ARCH_X86_64
#elif defined(__aarch64__)
#define LOCK_ARCH AUDIT_ARCH_AARCH64
#endif
// A call and what happens to it: an error, or one of the checks below
struct lock_call { int nr, act; };
enum { ONLY_THREADS = 1000, ONLY_SELF, ONLY_INTERNET, ONLY_KEEPING };
static struct lock_call locked[128]; static int locked_n;
static struct sock_filter bpf[600]; static int bpf_n;
static void op(int code, uint32_t k, int yes, int no) { bpf[bpf_n++] = (struct sock_filter)BPF_JUMP(code, k, yes, no); }
static void ret(uint32_t k) { op(BPF_RET | BPF_K, k, 0, 0); }
static void load(uint32_t at) { op(BPF_LD | BPF_W | BPF_ABS, at, 0, 0); }
static void refuse(const int *calls, int act) { for (; *calls != -2; calls++) locked[locked_n++] = (struct lock_call){*calls, act}; }
static int by_nr(const void *a, const void *b) { return ((const struct lock_call *)a)->nr - ((const struct lock_call *)b)->nr; }
// The kernel tries the filter with every call when it is set, so a search makes programs start sooner than a list.
static void search(int from, int to) {
  if (to - from > 3) {
    int mid = (from + to) / 2, at = bpf_n;
    op(BPF_JMP | BPF_JGE | BPF_K, locked[mid].nr, 0, 0); search(from, mid);
    if (bpf_n - at - 1 > 255) { errno = E2BIG; lock_failed("seccomp"); }
    bpf[at].jt = bpf_n - at - 1; search(mid, to);
    return;
  }
  for (; from < to; from++) {
    int at = bpf_n, act = locked[from].act;
    op(BPF_JMP | BPF_JEQ | BPF_K, locked[from].nr, 0, 0);
    if (act >= ONLY_THREADS) load(offsetof(struct seccomp_data, args));
    if (act == ONLY_THREADS) { op(BPF_JMP | BPF_JSET | BPF_K, 0x10000, 0, 1); ret(SECCOMP_RET_ALLOW); }
    if (act == ONLY_SELF) { op(BPF_JMP | BPF_JEQ | BPF_K, getpid(), 0, 1); ret(SECCOMP_RET_ALLOW); }
    if (act == ONLY_INTERNET) { op(BPF_JMP | BPF_JEQ | BPF_K, AF_INET, 1, 0); op(BPF_JMP | BPF_JEQ | BPF_K, AF_INET6, 0, 1); ret(SECCOMP_RET_ALLOW); }
    if (act == ONLY_KEEPING) {
      load(offsetof(struct seccomp_data, args) + (locked[from].nr == SYS_openat ? 16 : 8));
      op(BPF_JMP | BPF_JSET | BPF_K, O_TRUNC, 1, 0); ret(SECCOMP_RET_ALLOW);
      op(BPF_ALU | BPF_AND | BPF_K, O_ACCMODE, 0, 0); op(BPF_JMP | BPF_JEQ | BPF_K, O_WRONLY, 1, 0); op(BPF_JMP | BPF_JEQ | BPF_K, O_RDWR, 0, 1); ret(SECCOMP_RET_ALLOW);
    }
    ret(SECCOMP_RET_ERRNO | (act >= ONLY_THREADS ? EACCES : act));
    bpf[at].jf = bpf_n - at - 1;
  }
  ret(SECCOMP_RET_ALLOW);
}
static void lock_calls(const char *rules) {
  int all_w = allows(rules, 'W'), some_w = all_w || allows(rules, 'w'), net = allows(rules, 'N'), run = allows(rules, 'X') || allows(rules, 'x');
  int some_net = allows(rules, 'c') || allows(rules, 'l');
  load(offsetof(struct seccomp_data, arch)); op(BPF_JMP | BPF_JEQ | BPF_K, LOCK_ARCH, 1, 0); ret(SECCOMP_RET_KILL_PROCESS);
  load(offsetof(struct seccomp_data, nr));
#ifdef __x86_64__
  op(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1); ret(SECCOMP_RET_ERRNO | ENOSYS);  // the x32 calls
#endif
  // These go around the filter, or change the system. The numbers from 424 on are the same everywhere.
  refuse((int[]){425, 426, 427, -2}, ENOSYS);  // io_uring
  refuse((int[]){SYS_bpf, SYS_perf_event_open, SYS_mount, SYS_umount2, SYS_pivot_root, SYS_chroot, SYS_unshare, SYS_setns, SYS_kexec_load, SYS_init_module, SYS_finit_module, SYS_delete_module, SYS_add_key, SYS_request_key, SYS_keyctl, SYS_open_by_handle_at, SYS_swapon, SYS_swapoff, SYS_reboot, SYS_userfaultfd, 428, 429, 430, 431, 432, 433, 438, 442, -2}, EPERM);
  if (!run) {
    int copies = allows(rules, 'F');
    refuse((int[]){SYS_execve, SYS_execveat,
#ifdef SYS_fork
      SYS_vfork, copies ? SYS_vfork : SYS_fork,
#endif
      SYS_ptrace, SYS_process_vm_readv, SYS_process_vm_writev, 424, -2}, EACCES);
    refuse((int[]){435, -2}, ENOSYS);  // clone3, whose flags a filter cannot see. The C library then uses clone.
    if (!copies) refuse((int[]){SYS_clone, -2}, ONLY_THREADS);
    refuse((int[]){SYS_kill, SYS_tgkill, SYS_rt_sigqueueinfo, SYS_rt_tgsigqueueinfo, -2}, ONLY_SELF);
  }
  if (!net) refuse((int[]){SYS_socket, -2}, some_net ? ONLY_INTERNET : EACCES);
  // Landlock does not know these. For some files of all, a filter cannot tell which one is meant.
  if (!all_w && !run) refuse((int[]){
#ifdef SYS_chmod
    SYS_chmod, SYS_chown, SYS_lchown, SYS_utime, SYS_utimes, SYS_futimesat,
#endif
    SYS_fchmodat, SYS_fchownat, 452, SYS_setxattr, SYS_lsetxattr, SYS_removexattr, SYS_lremovexattr, -2}, EACCES);
  if (!some_w) refuse((int[]){SYS_fchmod, SYS_fchown, SYS_fsetxattr, SYS_fremovexattr, SYS_utimensat, SYS_truncate, -2}, EACCES);
  // Before Linux 6.2, Landlock does not know that a file is emptied, also by an `open` that is not for writing. For one that is, it checks the right to write.
  if (!all_w && !(ll_known & LL_TRUNCATE)) {
    if (some_w) refuse((int[]){SYS_truncate, -2}, EACCES);
    refuse((int[]){437, -2}, ENOSYS);  // openat2, whose flags a filter cannot see
    refuse((int[]){SYS_openat,
#ifdef SYS_open
      SYS_open,
#endif
      -2}, ONLY_KEEPING);
  }
  qsort(locked, locked_n, sizeof *locked, by_nr);
  search(0, locked_n);
  struct sock_fprog all = {bpf_n, bpf};
  if (prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &all)) lock_failed("seccomp");
}
void rt_lock(const char *rules) {
  lock_building = allows(rules, 'B');
  if (allows(rules, 'R') && allows(rules, 'W') && allows(rules, 'N') && allows(rules, 'X')) return;
  time_limit();
  if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)) lock_failed("no_new_privs");
  lock_files(rules); lock_calls(rules);
}
#else
int sandbox_init(const char *profile, uint64_t flags, char **error);
int sandbox_check(pid_t pid, const char *operation, int type, ...);
static char *sb_text; static size_t sb_len;
// Whether the sandbox around this program is the lockdown of a Water program that started it. That one forbids a service that does not exist, and
// not the one with the other name. Nothing is reported to the log of the system.
static int sb_refuses(const char *service) { return sandbox_check(getpid(), "mach-lookup", 2 | 0x40000000, service) != 0; }
static int sb_ours(void) { return sb_refuses("water.lockdown") && !sb_refuses("water.nothing"); }
static void sb_add(const char *before, const char *path, const char *after) {
  // The system compares paths without links in them.
  char *real = path ? realpath(path, 0) : 0; const char *p = real ? real : path ? path : "";
  sb_text = realloc(sb_text, sb_len + strlen(before) + 2 * strlen(p) + strlen(after) + 1); if (!sb_text) die_oom();
  char *w = stpcpy(sb_text + sb_len, before);
  for (; *p; p++) { if (*p == '"' || *p == '\\') *w++ = '\\'; *w++ = *p; }
  w = stpcpy(w, after); sb_len = w - sb_text; free(real);
}
static void sb_paths(const char *before, const char *const *ps) { for (; *ps; ps++) sb_add(before, *ps, "\"))"); }
// The system takes the rule for the narrower operation, wherever it stands. So this has to name the same one as `deny`.
#define SB_READ "(allow file-read-data (subpath \""
#define SB_WRITE "(allow file-write* (subpath \""
void rt_lock(const char *rules) {
  lock_building = allows(rules, 'B');
  int all_r = allows(rules, 'R'), all_w = allows(rules, 'W'), net = allows(rules, 'N'), run = allows(rules, 'X') || allows(rules, 'x');
  int some_net = allows(rules, 'c') || allows(rules, 'l');
  if (all_r && all_w && net && run) return;
  // macOS does not put a sandbox into another one. The one around this program stays in force.
  if (sandbox_check(getpid(), 0, 0)) {
    if (!lock_building && !sb_ours()) fputs("warning: this program already runs inside another sandbox, so macOS does not hold it to its capabilities. Only Water's own checks do: "
      "C code and programs that it starts can do all that the other sandbox allows\n", stderr);
    return;
  }
  // Afterwards the system may not tell where the program started.
  pthread_once(&start_once, find_start);
  sb_add("(version 1)(allow default)(deny mach-lookup (global-name \"water.lockdown\"))", 0, "");
  if (!all_r) {
    sb_add("(deny file-read-data)", 0, "");
    sb_paths(SB_READ, BASIC); sb_paths(SB_READ, DEVICES);
    sb_paths(SB_READ, (const char *const[]){"/System", "/usr/lib", "/usr/share", "/private/etc", "/private/var/db", "/private/var/run/resolv.conf", "/Library/Preferences", 0});
    if (run) {
      // Every program looks at the names in the top folder when it starts.
      sb_add("(allow file-read-data (literal \"/\"))", 0, "");
      sb_paths(SB_READ, (const char *const[]){"/usr", "/bin", "/sbin", "/opt", "/nix", "/dev", "/Library", "/Applications/Xcode.app", "/private/var/select", 0});
      char *dirs = strdup(getenv("PATH") ? getenv("PATH") : ""), *save = 0; if (!dirs) die_oom();
      for (char *d = strtok_r(dirs, ":", &save); d; d = strtok_r(0, ":", &save)) sb_add(SB_READ, d, "\"))");
      free(dirs);
    }
  }
  if (!all_w) {
    sb_add("(deny file-write*)", 0, ""); sb_paths(SB_WRITE, DEVICES);
    if (run) sb_add(SB_WRITE, "/dev", "\"))");
  }
  // Where whoever starts the program says that the certificates are
  if (!all_r && (net || some_net) && getenv("SSL_CERT_FILE")) sb_add(SB_READ, getenv("SSL_CERT_FILE"), "\"))");
  if (!net) sb_add("(deny network*)", 0, some_net ? "(allow network-outbound (literal \"/private/var/run/mDNSResponder\") (remote udp \"*:53\") (remote tcp \"*:53\"))" : "");
  if (!run) sb_add(allows(rules, 'F') ? "(deny process-exec*)(deny signal)(allow signal (target self))" : "(deny process-exec*)(deny process-fork)(deny signal)(allow signal (target self))", 0, "");
  for (const char *r = rules; *r; r += strlen(r) + 1) {
    if (*r == 'r' || *r == 'w') { char *p = *r == 'r' ? lock_read(rules, r + 1) : lock_folder(r + 1); sb_add(*r == 'r' ? SB_READ : SB_WRITE, p, "\"))"); free(p); }
    if (*r == 'x' && strchr(r, '/')) sb_add(SB_READ, r + 1, "\"))");
    if (*r == 'c' && !net) { sb_add("(allow network-outbound (remote tcp \"*:", 0, r + 1); sb_add("\") (remote udp \"*:", 0, r + 1); sb_add("\"))", 0, ""); }
    if (*r == 'l' && !net) { sb_add("(allow network-bind network-inbound (local tcp \"*:", 0, r + 1); sb_add("\") (local udp \"*:", 0, r + 1); sb_add("\"))", 0, ""); }
  }
  char *why = 0;
  if (sandbox_init(sb_text, 0, &why)) { if (!errno) errno = EPERM; lock_failed(why ? why : "sandbox_init"); }
  free(sb_text);
}
#endif

// What a worker writes down about a test, in memory that the main process sees too. The test's output is in the worker's file: `from`
// to `mid` came before the last run, and `mid` to `to` with it.
// `state` goes from UNTESTED to TESTING to TESTED. The main process makes it LATE when the time is over, and only one of the two can end TESTING.
// Then `was` is the worker that had the test, `tries` how often that happened, and `printed` where its output starts.
enum { UNTESTED, TESTING, TESTED, LATE };
// How a test failed: a failure of its own, with the smallest values that were found; the end of its process; what `assume` left out; too late
enum { FAILURE = 1, GONE, NONE_FIT, TOO_LATE };
typedef struct { _Atomic int state; int failed, runs, worker, given, was, tries; off_t from, mid, to, end, printed; char why[1000]; } Result;
typedef struct { pid_t pid; int done, out; Inside *in; } Worker;
static int64_t awake_ns(void) {
  struct timespec s;
#ifdef __APPLE__
  clock_gettime(CLOCK_UPTIME_RAW, &s);
#else
  clock_gettime(CLOCK_MONOTONIC, &s);
#endif
  return s.tv_sec * 1000000000ll + s.tv_nsec;
}
// Only to say what a worker had that did not get to the end
static void too_late(Result *r, const char *place, const Test *t) {
  char more[60] = ""; if (t->kind == 1 && r->runs) snprintf(more, sizeof more, ". %d input%s before passed", r->runs, r->runs == 1 ? "" : "s");
  snprintf(r->why, sizeof r->why, "%.900s%sstopped after %g s%s", place ? place : "", place ? ": " : "", t->limit / 1e9, more); r->failed = TOO_LATE;
}
// Runs a test with made-up inputs until enough of them fit, or one fails. If one does not fit, the same with sorted lists may.
enum { ENOUGH = 200, FEW = 20, TRIES = 20000 };
static int try_inputs(Test *t, Result *r) {
  int property = t->kind == 1, enough = property ? ENOUGH : 1;
  for (int tries = 0; r->runs < enough && tries < (property ? TRIES : 1); tries++) {
    in->order = replay = in->nchoice = 0; int how = run_once(t);
    while (how == SKIPPED && lists && in->order < 2) { in->order++; replay = 1; how = run_once(t); }
    r->runs += how != SKIPPED; if (how == FAILED) return 1;
  }
  return 0;
}
// `alone` is for a debugger: then nobody puts the parts of the output in order.
static void test_one(Test *t, Result *r, int alone) {
  int property = t->kind == 1, failed = 0, choices = 0; Proof *p = t->proof; in->phase = TRYING;
  rng = 0x9E3779B97F4A7C15u; const char *wrong = 0; char b[200]; proven_ = p && p->state & PROVEN;
  if (p && p->n && property) {
    choices = p->n; memcpy(in->best, p->values, p->n * sizeof *in->best); memcpy(in->choice, in->best, p->n * sizeof *in->best); in->nchoice = p->n; replay = 1;
    in->solved = 1; int how = run_once(t); in->solved = 0; failed = how == FAILED; r->given = failed ? BAD : how == FINE ? GOOD : 0;
    if (r->given == GOOD && p->state & SURE) { failed = 1; wrong = "it passed, although the solver says that it fails with these values. That is a mistake in `std.proof`"; }
  }
  if (!failed) {
    failed = try_inputs(t, r);
    if (failed && property) { shrink(t); choices = in->nchoice; r->given = 0; }
    else if (!failed && r->runs < (property ? FEW : 1) && !(p && p->state & PROVEN)) {
      failed = NONE_FIT; wrong = b;
      if (property) snprintf(b, sizeof b, "only %d of %d made-up inputs fit what `assume` asks for. Make values that fit from random ones", r->runs, TRIES);
      else snprintf(b, sizeof b, "what `assume` asks for is false, so nothing was tested");
    }
  }
  fflush(stdout); r->mid = lseek(1, 0, SEEK_CUR);
  if (failed && failed != NONE_FIT && property) { verbose_args = 1; in->solved = r->given != 0; memcpy(in->choice, in->best, choices * sizeof *in->best); in->nchoice = choices; replay = 1; run_once(t); verbose_args = in->solved = 0; }
  fflush(stdout); r->to = lseek(1, 0, SEEK_CUR);
  if (failed && !alone) { show_printed(); fflush(stdout); }
  r->end = lseek(1, 0, SEEK_CUR);
  if (failed) snprintf(r->why, sizeof r->why, "%.999s", wrong ? wrong : why_failed);
  in->order = 0; r->failed = failed;
}
// Shows the values of a test that another worker was stopped with: those that failed, or those with which it did not end.
static void test_again(Test *t, Result *r, const Inside *old) {
  int failure = old->phase == FOUND && r->tries == 1, n = failure || old->phase == FOUND ? old->best_n : old->nchoice;
  memcpy(in->choice, old->phase == FOUND ? old->best : old->choice, n * sizeof *in->choice); memcpy(in->best, in->choice, n * sizeof *in->best);
  in->nchoice = in->best_n = n; in->order = old->order; in->phase = old->phase; in->solved = old->solved; r->given = old->solved ? BAD : 0; replay = 1; r->mid = r->from; proven_ = t->proof && t->proof->state & PROVEN;
  verbose_args = failure ? 1 : ONLY_ARGS; int how = run_once(t); verbose_args = 0;
  fflush(stdout); r->to = lseek(1, 0, SEEK_CUR); if (failure && how == FAILED) { show_printed(); fflush(stdout); } r->end = lseek(1, 0, SEEK_CUR);
  if (failure && how == FAILED) { snprintf(r->why, sizeof r->why, "%.999s", why_failed); r->failed = FAILURE; r->given = 0; } else too_late(r, old->place, t);
  in->order = in->solved = 0;
}
static int fails(Test *t, Result *r) { return r->failed || (t->proof && (t->proof->state & (PROVEN | STRICT)) == STRICT); }
// What stands behind the name of a test, and below it
static void show_result(Test *t, Result *r) {
  Proof *p = t->proof; int proven = p && p->state & PROVEN, strict = p && !proven && p->state & STRICT, shrunk = t->kind == 1 && r->failed == FAILURE;
  printf("%s  %s", r->failed || strict ? "FAIL" : "ok  ", t->name);
  if (r->given && (shrunk || r->failed == TOO_LATE)) printf("  (with values from the proof:)");
  else if (shrunk) printf("  (after %d input%s, shrunk to:)", r->runs, r->runs == 1 ? "" : "s");
  else if (proven && !r->failed) printf("  (proven)");
  else if (p && !r->failed) { if (t->kind == 1) printf("  (%d inputs, not proven)", r->runs); else printf("  (not proven)"); }
  else if (!r->failed && t->kind == 1 && r->runs < ENOUGH) printf("  (%d inputs)", r->runs);
  puts("");
}
static void show_why(Test *t, Result *r) {
  Proof *p = t->proof;
  if (r->failed) printf("      %s\n", r->why);
  if (r->failed && *t->fakes) printf("      fakes: %s\n", t->fakes);
  if (p && r->failed && p->state & PROVEN) puts("      this is proven, so the mistake is in `std.proof`, or it is about memory or time, which a proof leaves out");
  if (p && !(p->state & PROVEN) && !(r->given == BAD && r->failed == FAILURE)) printf("      not proven: %s\n", p->why);
  if (!r->failed && r->given == GOOD) puts("      With these values, the test passes.");
}
// `again` is a test that was too late, or -1, and `old` what its worker had.
static void start_worker(Worker *w, int me, Test *t, Result *rs, int64_t n, _Atomic int64_t *next, int kind, const char *rules, int64_t again, const Inside *old) {
  int p[2]; w->in = mmap(0, sizeof *w->in, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0); if (w->in == MAP_FAILED) die_oom();
  atomic_store(&w->in->test, -1);
#ifdef __linux__
  w->out = syscall(SYS_memfd_create, "output", 1);
#else
  char name[] = "/tmp/water-test-XXXXXX"; w->out = mkstemp(name); if (w->out >= 0) { unlink(name); fcntl(w->out, F_SETFD, FD_CLOEXEC); }
#endif
  if (w->out < 0 || pipe(p) || (w->pid = fork()) < 0) { perror("cannot start the tests"); exit(1); }
  if (w->pid) { close(p[1]); w->done = p[0]; fcntl(p[0], F_SETFD, FD_CLOEXEC); return; }
  close(p[0]); fcntl(p[1], F_SETFD, FD_CLOEXEC);
#ifdef __linux__
  prctl(PR_SET_PDEATHSIG, SIGKILL);
#endif
  dup2(w->out, 1); dup2(w->out, 2);
  in = w->in;
  if (rules) rt_lock(rules);
  for (int64_t k; (k = again >= 0 ? again : atomic_fetch_add(next, 1)) < n;) {
    if ((t[k].kind == 2) != kind) continue;
    rs[k].worker = me; fflush(stdout); rs[k].from = lseek(1, 0, SEEK_CUR);
    in->place = 0; atomic_store(&in->began, awake_ns()); atomic_store(&rs[k].state, TESTING); atomic_store(&in->test, k);
    if (again >= 0) test_again(&t[k], &rs[k], old); else test_one(&t[k], &rs[k], 0);
    again = -1; atomic_store(&in->test, -1);
    // The main process stops this one.
    int was = TESTING; if (!atomic_compare_exchange_strong(&rs[k].state, &was, TESTED)) for (;;) pause();
    if (write(p[1], "", 1) != 1) break;
  }
  _exit(0);
}
static void copy_out(int fd, off_t from, off_t to) {
  char b[4096];
  while (from < to) { ssize_t n = pread(fd, b, to - from < 4096 ? to - from : 4096, from); if (n <= 0) return; fwrite(b, 1, n, stdout); from += n; }
}
// Runs the tests of one kind with `count` workers, and prints the results in the order of the file. A test that takes its worker down
// has failed, and a new worker does the rest.
// Nobody reads the output of a test that never ended from the start.
static void copy_end(int fd, off_t from, off_t to) {
  char c = 0; if (to - from > 2000) { from = to - 2000; while (from < to && pread(fd, &c, 1, from++) == 1 && c != '\n') {} puts("      ..."); }
  copy_out(fd, from, to);
}
// The milliseconds until one of the workers is too late, or until then for a test that starts now
static int time_left(Test *t, int64_t n, Worker *w, int *who, struct pollfd *f, int count) {
  int64_t now = awake_ns(), least = INT64_MAX, k; for (k = 0; k < n; k++) if (t[k].limit < least) least = t[k].limit;
  for (int i = 0; i < count; i++) if (f[i].fd >= 0 && (k = atomic_load(&w[who[i]].in->test)) >= 0) {
    int64_t left = atomic_load(&w[who[i]].in->began) + t[k].limit - now; if (left < least) least = left;
  }
  return least < 0 ? 0 : least / 1000000 >= INT_MAX ? INT_MAX : least / 1000000 + 1;
}
static int64_t run_kind(Test *t, Result *rs, int64_t n, int kind, int count, const char *rules) {
  _Atomic int64_t *next = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0); if (next == MAP_FAILED) die_oom();
  // Files of workers that ended are kept, because their tests may not be printed yet.
  int room = count, used = count; int64_t bad = 0, shown = 0;
  Worker *w = calloc(room, sizeof *w); struct pollfd *f = calloc(count, sizeof *f); int *who = calloc(count, sizeof *who); if (!w || !f || !who) die_oom();
  fflush(stdout);
  for (int i = 0; i < count; i++) { start_worker(&w[i], i, t, rs, n, next, kind, rules, -1, 0); f[i] = (struct pollfd){w[i].done, POLLIN, 0}; who[i] = i; }
  while (shown < n) {
    if ((t[shown].kind == 2) != kind) { shown++; continue; }
    Result *r = &rs[shown];
    if (atomic_load(&r->state) == TESTED) {
      int out = w[r->worker].out; copy_out(out, r->from, r->mid);
      show_result(&t[shown], r);
      if (r->failed) copy_out(out, r->mid, r->to);
      if (r->tries && r->failed == TOO_LATE) { struct stat s; fstat(w[r->was].out, &s); copy_end(w[r->was].out, r->printed, s.st_size); }
      show_why(&t[shown], r); if (r->failed) copy_out(out, r->to, r->end);
      if (r->tries && r->failed == TOO_LATE) { Inside *mine = in; in = w[r->was].in; show_printed(); in = mine; }
      bad += fails(&t[shown], r);
      shown++; continue;
    }
    fflush(stdout);
    if (poll(f, count, time_left(t, n, w, who, f, count)) < 0) for (int i = 0; i < count; i++) f[i].revents = 0;
    int64_t now = awake_ns();
    for (int i = 0; i < count; i++) {
      if (f[i].fd < 0) continue;
      int st = 0, me = who[i], was = TESTING; int64_t late = atomic_load(&w[me].in->test);
      if (late >= 0 && (now - atomic_load(&w[me].in->began) < t[late].limit || !atomic_compare_exchange_strong(&rs[late].state, &was, LATE))) late = -1;
      if (late >= 0) kill(w[me].pid, SIGKILL);
      char b[64]; if (late < 0 && (!f[i].revents || read(f[i].fd, b, sizeof b) > 0)) continue;
      while (waitpid(w[me].pid, &st, 0) < 0 && errno == EINTR) {}
      close(f[i].fd); f[i].fd = -1; int lost = 0;
      for (int64_t k = 0; k < n; k++) if ((t[k].kind == 2) == kind && rs[k].worker == me && atomic_load(&rs[k].state) == TESTING) {
        struct stat s; fstat(w[me].out, &s); rs[k].mid = rs[k].from; rs[k].to = rs[k].end = s.st_size; rs[k].failed = GONE; lost = 1;
        if (WIFSIGNALED(st)) snprintf(rs[k].why, sizeof rs[k].why, "the test was stopped by signal %d (%s)", WTERMSIG(st), strsignal(WTERMSIG(st)));
        else snprintf(rs[k].why, sizeof rs[k].why, "the test ended its program with the code %d", WEXITSTATUS(st));
        atomic_store(&rs[k].state, TESTED);
      }
      int64_t again = -1;
      if (late >= 0) {
        Result *x = &rs[late]; if (!x->tries++) x->printed = x->from;
        x->was = me; lost = 1;
        if (t[late].kind == 1 && x->tries < 3) again = late;
        else { x->mid = x->to = x->end = x->from; x->given = 0; too_late(x, w[me].in->place, &t[late]); atomic_store(&x->state, TESTED); }
      }
      if (!lost && st) { fprintf(stderr, "cannot run the tests\n"); struct stat s; fstat(w[me].out, &s); copy_out(w[me].out, 0, s.st_size); fflush(stdout); exit(1); }
      if (!lost) continue;
      if (used == room) { room *= 2; w = realloc(w, room * sizeof *w); if (!w) die_oom(); }
      start_worker(&w[used], used, t, rs, n, next, kind, rules, again, w[me].in); f[i].fd = w[used].done; who[i] = used++;
    }
  }
  for (int i = 0; i < count; i++) if (f[i].fd >= 0) { while (waitpid(w[who[i]].pid, 0, 0) < 0 && errno == EINTR) {} close(f[i].fd); }
  for (int i = 0; i < used; i++) { close(w[i].out); munmap(w[i].in, sizeof *w[i].in); }
  free(w); free(f); free(who); munmap((void *)next, 4096); return bad;
}
// Only the tests that the arguments name, or all.
static Test *chosen(Test *t, int64_t *n) {
  if (g_argc < 2) return t;
  int64_t kept = 0; char *seen = calloc(g_argc, 1); Test *some = calloc(*n + 1, sizeof *some); if (!seen || !some) die_oom();
  for (int64_t k = 0; k < *n; k++) {
    int hit = 0;
    for (int i = 1; i < g_argc; i++) if (!strcmp(g_argv[i], t[k].name)) hit = seen[i] = 1;
    if (hit) some[kept++] = t[k];
  }
  for (int i = 1; i < g_argc; i++) if (!seen[i]) { fprintf(stderr, "there is no test \"%s\"\n", g_argv[i]); exit(1); }
  free(seen); *n = kept; return some;
}
// For a debugger: one after the other, in this process.
int rt_debug_tests(Test *t, int64_t n, int64_t live, const char *rules, const char *live_rules) {
  t = chosen(t, &n); int64_t bad = 0, lives = 0;
  if (live) for (int64_t k = 0; k < n; k++) lives += t[k].kind == 2;
  if (lives) rules = live_rules;
  if (rules) rt_lock(rules);
  for (int64_t k = 0; k < n; k++) {
    if (t[k].kind == 2 && !live) { printf("skip  %s\n", t[k].name); continue; }
    Result r = {0}; test_one(&t[k], &r, 1); bad += fails(&t[k], &r);
    show_result(&t[k], &r); show_why(&t[k], &r); if (r.failed) show_printed();
  }
  return bad != 0;
}
// `rules` are for `rt_lock`, or 0 without a lockdown: for tests without capabilities, and for live ones.
int rt_run_tests(Test *t, int64_t n, int64_t live, const char *rules, const char *live_rules) {
  int64_t same = (int64_t)t[n].name;  // how many tests `water test --changed` has left out
  const char *ended = getenv("WATER_ENDED"); unsetenv("WATER_ENDED");
  t = chosen(t, &n); int64_t lives = 0, bad = 0; long cores = sysconf(_SC_NPROCESSORS_ONLN);
  for (int64_t k = 0; k < n; k++) lives += t[k].kind == 2;
  Result *rs = mmap(0, (n + 1) * sizeof *rs, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0); if (rs == MAP_FAILED) die_oom();
  int64_t count = n - lives < cores ? n - lives : cores; if (count > 64) count = 64;
  if (count > 0) bad += run_kind(t, rs, n, 0, count, rules);
  if (live && lives) bad += run_kind(t, rs, n, 1, 1, live_rules);
  if (!live) for (int64_t k = 0; k < n; k++) if (t[k].kind == 2) printf("skip  %s\n", t[k].name);
  // For `water test`: how each test ended
  FILE *f = ended ? fopen(ended, "w") : 0;
  if (f) { for (int64_t k = 0; k < n; k++) putc(rs[k].state != TESTED ? 's' : fails(&t[k], &rs[k]) ? 'F' : '.', f); fclose(f); }
  if (!live) n -= lives;
  printf("%lld passed, %lld failed", (long long)(n - bad), (long long)bad);
  if (!live && lives) printf(", %lld skipped (`water test --live` runs them)", (long long)lives);
  int64_t proven = 0, open = 0;
  for (int64_t k = 0; k < n + (live ? 0 : lives); k++) if (t[k].proof && (live || t[k].kind != 2)) { if (t[k].proof->state & PROVEN) proven++; else open++; }
  if (proven) printf(", %lld proven", (long long)proven);
  if (open) printf(", %lld not proven", (long long)open);
  if (same) printf(", %lld not run again", (long long)same);
  puts(""); return bad != 0;
}

extern int water_main(void);
#ifndef WORKER
int main(int argc, char **argv) { g_argc = argc; g_argv = argv; return run_main(); }
#endif
