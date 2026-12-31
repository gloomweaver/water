// SPDX-License-Identifier: MIT-0

// Part of programs built with `--profile`: notes where each thread is while it uses a processor. It starts before `main`, and before
// the lockdown. The notes are in a file that is mapped into memory, so they are complete even if the program crashes.
// compiler/profile.water reads the file.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

enum { SLOTS = 1 << 17, WORDS = 1 << 23, DEEP = 400, EVERY = 1000000 };  // a sample for each millisecond
// `at` is where the addresses of a stack start in `words`, the innermost first. A slot is taken when it has a hash.
// `copied` is how many bytes of values were copied there.
typedef struct { _Atomic uint64_t hash; uint64_t at, n; _Atomic uint64_t ns, copied; } Slot;
typedef struct {
  char magic[8]; uint64_t slots, words, slide, wall;  // `wall` is up to date with each sample, in case the program is stopped
  _Atomic uint64_t used, lost, samples; uint64_t low, high;
  char exe[4096 - 80];
} Head;
static Head *head; static Slot *slots; static uint64_t *words;
static uintptr_t low, high;  // the program's own code
static int file; static struct timespec began;
extern void (*rt_thread_begins)(void), (*rt_thread_ends)(void);
void *rt_runner(void); uintptr_t rt_task_top(void *runner, uintptr_t sp);
// The upper end of the stack that is in use: the one of the thread, or of the task that runs on it. In between there is none to follow.
typedef struct { uintptr_t low, top; void *runner; } Stack;
static uintptr_t top_at(const Stack *s, uintptr_t sp) { return sp >= s->low && sp < s->top ? s->top : rt_task_top(s->runner, sp); }

static uint64_t since(clockid_t c, const struct timespec *from) {
  struct timespec t; clock_gettime(c, &t);
  return (t.tv_sec - (from ? from->tv_sec : 0)) * 1000000000ull + t.tv_nsec - (from ? from->tv_nsec : 0);
}
static void note(const uint64_t *pc, int n, uint64_t ns, uint64_t copied) {
  uint64_t h = 1469598103934665603u;
  for (int i = 0; i < n; i++) h = (h ^ pc[i]) * 1099511628211u, h ^= h >> 29;
  if (!h) h = 1;
  if (!copied) atomic_fetch_add_explicit(&head->samples, 1, memory_order_relaxed);
  head->wall = since(CLOCK_MONOTONIC, &began);
  for (uint64_t k = h % SLOTS, tries = 0; tries < 64; k = (k + 1) % SLOTS, tries++) {
    uint64_t was = 0;
    if (atomic_compare_exchange_strong(&slots[k].hash, &was, h)) {
      uint64_t at = atomic_fetch_add(&head->used, n);
      if (at + n <= WORDS) { memcpy(words + at, pc, n * 8); slots[k].at = at; slots[k].n = n; }
    } else if (was != h) continue;
    atomic_fetch_add_explicit(&slots[k].ns, ns, memory_order_relaxed); atomic_fetch_add_explicit(&slots[k].copied, copied, memory_order_relaxed);
    return;
  }
  atomic_fetch_add_explicit(&head->lost, ns, memory_order_relaxed);
}
// Follows the frame pointers, which all of the program's own code has. The system's libraries may have none, so there the first
// address of the program's code on the stack says who called.
static int walk(uint64_t *pc, uintptr_t ip, uintptr_t sp, uintptr_t fp, uintptr_t lr, uintptr_t top) {
  int n = 0; uintptr_t from = 0; pc[n++] = ip;
  if (ip < low || ip >= high) {
    from = lr >= low && lr < high ? lr : 0;
    for (uintptr_t p = sp & ~7ul, end = p + 4096 < top ? p + 4096 : top; !from && p + 8 <= end; p += 8) {
      uintptr_t x = *(uintptr_t *)p;
      if (x >= low && x < high) from = x;
    }
    if (from) pc[n++] = from;
  }
  for (uintptr_t last = sp; n < DEEP && fp >= last && fp + 16 <= top && !(fp & 7); ) {
    uintptr_t *f = (uintptr_t *)fp;
    if (!f[1]) break;
    pc[n++] = f[1] & 0x0000ffffffffffff; last = fp + 16; fp = f[0];
  }
  // The frames may have it as well.
  if (from) for (int i = 2; i < n; i++) if (pc[i] >= low && pc[i] < high) {
    if (pc[i] == from) memmove(pc + 1, pc + 2, (--n - 1) * sizeof *pc);
    break;
  }
  return n;
}

#ifdef __linux__
#include <link.h>
#include <sys/syscall.h>
#include <ucontext.h>
#ifndef sigev_notify_thread_id
#define sigev_notify_thread_id _sigev_un._tid
#endif
static __thread Stack stack; static __thread uint64_t spent; static __thread timer_t timer;
static void tick(int sig, siginfo_t *i, void *u) {
  (void)sig; (void)i; int e = errno; const mcontext_t *m = &((ucontext_t *)u)->uc_mcontext; uint64_t pc[DEEP];
  if (!stack.top) return;
#ifdef __aarch64__
  int n = walk(pc, m->pc, m->sp, m->regs[29], m->regs[30], top_at(&stack, m->sp));
#else
  int n = walk(pc, m->gregs[REG_RIP], m->gregs[REG_RSP], m->gregs[REG_RBP], 0, top_at(&stack, m->gregs[REG_RSP]));
#endif
  uint64_t now = since(CLOCK_THREAD_CPUTIME_ID, 0); note(pc, n, now - spent, 0); spent = now; errno = e;
}
static void thread_begins(void) {
  pthread_attr_t a; void *p; size_t n;
  if (pthread_getattr_np(pthread_self(), &a)) return;
  pthread_attr_getstack(&a, &p, &n); pthread_attr_destroy(&a);
  spent = since(CLOCK_THREAD_CPUTIME_ID, 0);
  struct sigevent s = {0}; s.sigev_notify = SIGEV_THREAD_ID; s.sigev_signo = SIGPROF; s.sigev_notify_thread_id = syscall(SYS_gettid);
  struct itimerspec t = {{0, EVERY}, {0, EVERY}};
  if (timer_create(CLOCK_THREAD_CPUTIME_ID, &s, &timer)) return;
  stack = (Stack){(uintptr_t)p, (uintptr_t)p + n, rt_runner()}; timer_settime(timer, 0, &t, 0);
}
static void thread_ends(void) { if (stack.top) { stack.top = 0; timer_delete(timer); } }
static int own(struct dl_phdr_info *i, size_t size, void *u) {
  (void)size; (void)u; head->slide = i->dlpi_addr;
  for (int k = 0; k < i->dlpi_phnum; k++) if (i->dlpi_phdr[k].p_type == PT_LOAD && i->dlpi_phdr[k].p_flags & PF_X) {
    low = i->dlpi_addr + i->dlpi_phdr[k].p_vaddr; high = low + i->dlpi_phdr[k].p_memsz;
  }
  return 1;  // the program itself comes first
}
static uintptr_t my_top(uintptr_t sp) { return stack.top ? top_at(&stack, sp) : 0; }
static void begin(void) {
  dl_iterate_phdr(own, 0);
  ssize_t n = readlink("/proc/self/exe", head->exe, sizeof head->exe - 1); (void)n;
  struct sigaction s = {0}; s.sa_sigaction = tick; s.sa_flags = SA_SIGINFO | SA_RESTART; sigemptyset(&s.sa_mask); sigaction(SIGPROF, &s, 0);
  thread_begins();
}
#else
#include <mach-o/dyld.h>
#include <mach-o/getsect.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
// A thread of its own stops the others for a moment, because a timer's signal goes to any thread here.
enum { THREADS = 1024 };
static struct { _Atomic int used; mach_port_t port; Stack stack; } threads[THREADS];
static __thread int mine = -1;
static int runs(mach_port_t t) {
  thread_basic_info_data_t b; mach_msg_type_number_t n = THREAD_BASIC_INFO_COUNT;
  return !thread_info(t, THREAD_BASIC_INFO, (thread_info_t)&b, &n) && b.run_state == TH_STATE_RUNNING;
}
static void thread_begins(void) {
  for (int i = 0; i < THREADS; i++) {
    int no = 0;
    if (!atomic_compare_exchange_strong(&threads[i].used, &no, 1)) continue;
    threads[i].port = pthread_mach_thread_np(pthread_self()); uintptr_t top = (uintptr_t)pthread_get_stackaddr_np(pthread_self());
    threads[i].stack = (Stack){top - pthread_get_stacksize_np(pthread_self()), top, rt_runner()};
    atomic_store(&threads[i].used, 2); mine = i; return;
  }
}
static pthread_mutex_t looks = PTHREAD_MUTEX_INITIALIZER;
static void thread_ends(void) { if (mine >= 0) { pthread_mutex_lock(&looks); atomic_store(&threads[mine].used, 0); pthread_mutex_unlock(&looks); mine = -1; } }
static void *sampler(void *u) {
  (void)u; uint64_t pc[DEEP], last = since(CLOCK_MONOTONIC, 0);
  mach_timebase_info_data_t b; mach_timebase_info(&b); uint64_t every = (uint64_t)EVERY * b.denom / b.numer, at = mach_absolute_time();
  // Without this, a sleep of 1 ms can take 10. A round needs a few microseconds for each thread.
  thread_time_constraint_policy_data_t c = {every, every / 10, every / 2, 1};
  thread_policy_set(pthread_mach_thread_np(pthread_self()), THREAD_TIME_CONSTRAINT_POLICY, (thread_policy_t)&c, THREAD_TIME_CONSTRAINT_POLICY_COUNT);
  for (;;) {
    uint64_t t = mach_absolute_time(); at = at + every > t ? at + every : t + every; mach_wait_until(at);
    // The system counts a thread's own time in steps of about 10 ms, so a thread that runs gets the time since the last look.
    uint64_t now = since(CLOCK_MONOTONIC, 0), step = now - last; last = now;
    pthread_mutex_lock(&looks);
    for (int i = 0; i < THREADS; i++) {
      if (atomic_load(&threads[i].used) != 2) continue;
      mach_port_t p = threads[i].port; int n = 0;
      if (!runs(p) || thread_suspend(p)) continue;
#ifdef __aarch64__
      arm_thread_state64_t s; mach_msg_type_number_t c = ARM_THREAD_STATE64_COUNT;
      if (!thread_get_state(p, ARM_THREAD_STATE64, (thread_state_t)&s, &c))
        n = walk(pc, arm_thread_state64_get_pc(s), arm_thread_state64_get_sp(s), arm_thread_state64_get_fp(s), arm_thread_state64_get_lr(s),
                 top_at(&threads[i].stack, arm_thread_state64_get_sp(s)));
#else
      x86_thread_state64_t s; mach_msg_type_number_t c = x86_THREAD_STATE64_COUNT;
      if (!thread_get_state(p, x86_THREAD_STATE64, (thread_state_t)&s, &c)) n = walk(pc, s.__rip, s.__rsp, s.__rbp, 0, top_at(&threads[i].stack, s.__rsp));
#endif
      thread_resume(p);
      if (n) note(pc, n, step, 0);
    }
    pthread_mutex_unlock(&looks);
  }
  return 0;
}
static uintptr_t my_top(uintptr_t sp) { return mine >= 0 ? top_at(&threads[mine].stack, sp) : 0; }
static void begin(void) {
  uint32_t n = sizeof head->exe; _NSGetExecutablePath(head->exe, &n);
  const struct mach_header_64 *h = (const void *)_dyld_get_image_header(0); unsigned long size = 0;
  head->slide = _dyld_get_image_vmaddr_slide(0); low = (uintptr_t)getsectiondata(h, "__TEXT", "__text", &size); high = low + size;
  thread_begins();
  pthread_t t; if (!pthread_create(&t, 0, sampler, 0)) pthread_detach(t);
}
#endif

// Each large copy is noted. Of the small ones, about every 64 KB one is, and stands for all since the last: noting takes longer than copying.
extern void (*rt_copies)(int64_t n);
enum { COPIES = 1 << 16 };
static __thread uint64_t small, next = COPIES, dice = 1;
static __attribute__((noinline)) void copies(int64_t n) {
  if (n < COPIES) {
    small += n;
    if (small < next) return;
    // Another distance each time, or a loop with several copies would always show the same one.
    dice = dice * 6364136223846793005u + 1442695040888963407u; next = COPIES / 2 + (dice >> 48);
    n = small; small = 0;
  }
  uintptr_t *f = __builtin_frame_address(0); uint64_t pc[DEEP]; uintptr_t top = my_top((uintptr_t)f);
  if (top) note(pc, walk(pc, (f[1] & 0x0000ffffffffffff) - 1, (uintptr_t)f, f[0], 0, top), 0, n);
}
__attribute__((constructor)) static void start(void) {
  const char *to = getenv("WATER_PROFILE"); char name[1024];
  if (!to || !*to) {
    // In the folder where it runs
#ifdef __linux__
    char me[1024]; ssize_t n = readlink("/proc/self/exe", me, sizeof me - 1); if (n < 0) n = 0;
    me[n] = 0;
#else
    char me[1024]; uint32_t n = sizeof me; if (_NSGetExecutablePath(me, &n)) me[0] = 0;
#endif
    const char *last = strrchr(me, '/'); snprintf(name, sizeof name, "%s.samples", last ? last + 1 : "program"); to = name;
  }
  size_t all = sizeof(Head) + SLOTS * sizeof(Slot) + (size_t)WORDS * 8;
  file = open(to, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
  void *p = file < 0 || ftruncate(file, all) ? MAP_FAILED : mmap(0, all, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
  if (p == MAP_FAILED) { fprintf(stderr, "cannot write the profile to %s: %s\n", to, strerror(errno)); exit(1); }
  unsetenv("WATER_PROFILE");  // Programs that this one starts are not part of it.
  head = p; slots = (Slot *)(head + 1); words = (uint64_t *)(slots + SLOTS); head->slots = SLOTS; head->words = WORDS;
  rt_thread_begins = thread_begins; rt_thread_ends = thread_ends; rt_copies = copies;
  clock_gettime(CLOCK_MONOTONIC, &began); begin(); head->low = low; head->high = high; memcpy(head->magic, "water-2", 8);
}
__attribute__((destructor)) static void stop(void) { if (head) { thread_ends(); head->wall = since(CLOCK_MONOTONIC, &began); } }
