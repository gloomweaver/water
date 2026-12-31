// SPDX-License-Identifier: MIT-0

// The process behind `eval`, together with `compiler/worker.water`, the JIT and a runtime of its own. Three kinds of processes run
// this: the first one starts workers, a worker compiles, and each run of the code is a copy of its worker. All of them are locked
// before they see a single byte from outside. This file is compiled as the end of `rt.c`, whose memory functions count for it.
#include <sys/resource.h>
enum { DONE, INVALID, OUT_OF_FUEL, OUT_OF_MEMORY, TIMED_OUT, CRASHED, NO_SANDBOX };
typedef struct { int32_t state, line; int64_t n; } Answer;
static int client = -1, answer_fd = -1, locked_in; static int64_t job_timeout;
static int64_t rt_fuel;
extern int water_inner(void);

static int send_all(int fd, const void *p, int64_t n) {
  for (const char *b = p; n > 0;) { ssize_t k = write(fd, b, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) return 0; b += k; n -= k; }
  return 1;
}
static int get_all(int fd, void *p, int64_t n) {
  for (char *b = p; n > 0;) { ssize_t k = read(fd, b, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) return 0; b += k; n -= k; }
  return 1;
}
static void answer(int fd, int state, int line, const char *p, int64_t n) {
  Answer a = {state, line, n}; if (!send_all(fd, &a, sizeof a) || !send_all(fd, p, n)) _exit(1);
}

// ---- the lock

#ifdef __linux__
static int filter(const int *calls, int kills) {
  bpf_n = locked_n = 0;
  load(offsetof(struct seccomp_data, arch)); op(BPF_JMP | BPF_JEQ | BPF_K, LOCK_ARCH, 1, 0); ret(SECCOMP_RET_KILL_PROCESS);
  load(offsetof(struct seccomp_data, nr));
#ifdef __x86_64__
  op(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1); ret(SECCOMP_RET_KILL_PROCESS);
#endif
  // Unlike `rt_lock`, this lists what is allowed. Memory never becomes executable in a run.
  for (; *calls != -2; calls++) { op(BPF_JMP | BPF_JEQ | BPF_K, *calls, 0, 1); ret(SECCOMP_RET_ALLOW); }
  for (int k = 0; k < 2; k++) {
    int at = bpf_n; op(BPF_JMP | BPF_JEQ | BPF_K, k ? SYS_mprotect : SYS_mmap, 0, 0);
    load(offsetof(struct seccomp_data, args) + 16);
    if (kills) { op(BPF_JMP | BPF_JSET | BPF_K, PROT_EXEC, 0, 1); ret(SECCOMP_RET_ERRNO | EACCES); }
    else { op(BPF_ALU | BPF_AND | BPF_K, PROT_WRITE | PROT_EXEC, 0, 0); op(BPF_JMP | BPF_JEQ | BPF_K, PROT_WRITE | PROT_EXEC, 0, 1); ret(SECCOMP_RET_ERRNO | EACCES); }
    ret(SECCOMP_RET_ALLOW); bpf[at].jf = bpf_n - at - 1;
  }
  // The limits of this process, but not of others
  if (!kills) {
    op(BPF_JMP | BPF_JEQ | BPF_K, SYS_prlimit64, 0, 3);
    load(offsetof(struct seccomp_data, args)); op(BPF_JMP | BPF_JEQ | BPF_K, 0, 0, 1); ret(SECCOMP_RET_ALLOW);
  }
  ret(SECCOMP_RET_ERRNO | EPERM);
  struct sock_fprog all = {bpf_n, bpf};
  return !prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) && !prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &all);
}
#define BOTH SYS_read, SYS_write, SYS_exit, SYS_exit_group, SYS_munmap, SYS_mremap, SYS_madvise, SYS_brk, SYS_futex, SYS_rt_sigreturn, SYS_rt_sigprocmask, SYS_clock_gettime, SYS_getpid, SYS_gettid, SYS_close, SYS_fstat, SYS_lseek
static int lock_workers(void) {
  return filter((int[]){BOTH, SYS_clone, SYS_wait4, SYS_ppoll, SYS_recvmsg, SYS_rt_sigaction, SYS_setitimer, SYS_pipe2, SYS_dup3, SYS_fcntl, SYS_prctl, SYS_seccomp, SYS_getrandom, SYS_membarrier,
    SYS_sched_getaffinity, SYS_set_robust_list, SYS_sigaltstack, 334 /* rseq on x86-64 */,
#ifdef SYS_poll
    SYS_poll,
#endif
#ifdef SYS_dup2
    SYS_dup2,
#endif
    -2}, 0);
}
static int lock_run(void) { return filter((int[]){BOTH, -2}, 1); }
#else
static int lock_workers(void) {
  char *why = 0;
  if (sandbox_check(getpid(), 0, 0)) return 0;
  return !sandbox_init("(version 1)(deny default)(allow process-fork)(allow signal (target self))(allow signal (target children))(allow sysctl-read)", 0, &why);
}
static int lock_run(void) { return 1; }
#endif

// ---- the first process

void water_eval_main(int control) {
  int null = open("/dev/null", O_RDWR);
  for (int i = 0; i < 3; i++) dup2(null, i);
  if (control != 3) { dup2(control, 3); control = 3; }
  // Nothing that the program had open stays open here.
  long most = sysconf(_SC_OPEN_MAX); if (most > 4096 || most < 0) most = 4096;
#ifdef __linux__
  if (syscall(436, 4, ~0u, 0))
#endif
  for (int i = 4; i < most; i++) close(i);
  signal(SIGPIPE, SIG_IGN); signal(SIGCHLD, SIG_IGN); signal(SIGINT, SIG_IGN);
#ifdef __linux__
  struct rlimit r = {2ll << 30, 2ll << 30}; setrlimit(RLIMIT_DATA, &r);
#endif
  // The same depth of calls everywhere, whatever the program was started with
  struct rlimit deep;
  if (!getrlimit(RLIMIT_STACK, &deep)) { deep.rlim_cur = deep.rlim_max < 8 << 20 ? deep.rlim_max : 8 << 20; setrlimit(RLIMIT_STACK, &deep); }
  setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0});
  locked_in = lock_workers();
  while (1) {
    char byte, room[CMSG_SPACE(sizeof(int))];
    struct iovec v = {&byte, 1}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = room, .msg_controllen = sizeof room};
    ssize_t k = recvmsg(control, &m, 0);
    if (k < 0 && errno == EINTR) continue;
    if (k <= 0) _exit(0);
    struct cmsghdr *c = CMSG_FIRSTHDR(&m); if (!c || c->cmsg_type != SCM_RIGHTS) continue;
    memcpy(&client, CMSG_DATA(c), sizeof client);
    if (write(client, "", 1) != 1) { close(client); continue; }
    pid_t p = fork();
    if (p) { close(client); continue; }
    close(control); signal(SIGCHLD, SIG_DFL);
    water_inner(); _exit(0);
  }
}

// ---- a worker

static void too_slow(int s) { (void)s; Answer a = {TIMED_OUT, 0, 0}; ssize_t k = write(client, &a, sizeof a); (void)k; _exit(0); }
static void timer(int64_t ns) { struct itimerval t = {{0, 0}, {ns / 1000000000, ns % 1000000000 / 1000}}; if (ns && !t.it_value.tv_sec && !t.it_value.tv_usec) t.it_value.tv_usec = 1; setitimer(ITIMER_REAL, &t, 0); }
void rt_worker_refuse(Str *why, int64_t line) { timer(0); answer(client, INVALID, line, why->p, why->n); }
void rt_worker_next(Str *o) {
  int64_t head[2]; if (!get_all(client, head, sizeof head)) _exit(0);
  if (!locked_in) { answer(client, NO_SANDBOX, 0, "", 0); _exit(0); }
  job_timeout = head[1]; signal(SIGALRM, too_slow);
  Str s = new_str(head[0]); if (!get_all(client, s.p, s.n)) _exit(0);
  // The clock starts when the job is here.
  timer(job_timeout); *o = s;
}
typedef struct { const char *name; const void *at; } Symbol;
const void *water_jit(const char *ir, size_t n, const char *entry, const Symbol *known, const int64_t *fuel, void **held, char *why, size_t room);
void water_jit_free(void *held);
// What the code may call. None of these can reach anything outside of its own memory.
#define PURE(f) f(arena_free) f(arena_new) f(arena_set) f(alloc) f(atomic_add) f(atomic_cas) f(atomic_load) f(atomic_swap) f(bad_lanes) f(bad_slice) f(bytes_text) f(c_free) f(catch) f(clz) f(ctz) f(div_zero) f(dtosi) f(dtoui) f(dump) \
  f(dump_int) f(env_new) f(eval_give) f(eval_taken) f(fail) f(failed) f(fits) f(fn_copy) f(fn_drop) f(fn_leave) f(grow) f(hash_int) f(hash_str) f(last_error) f(list_drop) f(list_dup) \
  f(list_leave) f(list_new) f(list_swap) f(map_seed) f(null) f(oob) f(overflow) f(panic) f(panic_at) f(parse_f64) f(popcnt) f(scope_open) f(scope_group) f(scope_cancel) f(cancels) f(stoppable) f(show_add) f(show_begin) f(show_bool) f(show_char) f(show_charq) f(show_end) f(show_f32) \
  f(show_f64) f(show_crash) f(show_fail) f(show_int) f(show_lit) f(show_span) f(show_str) f(show_strq) f(show_uint) f(soa_dup) f(soa_grow) f(soa_leave) f(stosi) f(stoui) f(str_append) f(str_cmp) f(str_concat) f(str_copy) \
  f(str_cut) f(str_drop) f(str_eq) f(str_find) f(str_join) f(str_leave) f(str_set) f(take) f(take_below) f(take_char) f(take_from) f(take_list) f(take_ok) f(take_str) f(take_up) f(bad_shift) f(str_add) f(sum_fits) f(unfit) f(vand) f(vany) f(vnot) f(vor) f(vxor)
void rt_eval_taken(void); void rt_eval_give(void);
#define ENTRY(n) {"rt_" #n, (const void *)rt_##n},
static const Symbol allowed[] = {PURE(ENTRY) {"memset", (const void *)memset}, {"memcpy", (const void *)memcpy}, {"memmove", (const void *)memmove}, {"memcmp", (const void *)memcmp}, {0, 0}};
// The last pieces of code. The oldest one leaves when there is no room.
enum { KEPT = 64 };
static struct { char *key; int64_t n; void *held; int (*run)(void); int64_t used; } kept[KEPT]; static int current_code; static int64_t tick;
int64_t rt_worker_has(Str *key) {
  for (int i = 0; i < KEPT; i++) if (kept[i].key && kept[i].n == key->n && !memcmp(kept[i].key, key->p, key->n)) { kept[i].used = ++tick; current_code = i; return 1; }
  return 0;
}
void rt_worker_add(Str *key, Str *ir) {
  int at = 0; for (int i = 1; i < KEPT; i++) if (kept[i].used < kept[at].used) at = i;
  if (kept[at].key) { free(kept[at].key); water_jit_free(kept[at].held); kept[at].key = 0; }
  char why[500]; void *held; const void *f = water_jit(ir->p, ir->n, "water_main", allowed, &rt_fuel, &held, why, sizeof why);
  current_code = -1;
  if (!f) {
    // Only functions that need something outside are not in the list.
    const char *what = strstr(why, "$rt_chan") || strstr(why, "$rt_arc") ? "channels or an `Arc`" : strstr(why, "$rt_ast") ? "code as a tree" : "what belongs to files, programs or the network"; char said[200];
    int n = snprintf(said, sizeof said, "code for `eval` cannot use %s", what);
    timer(0); answer(client, INVALID, 0, said, n); return;
  }
  kept[at].key = malloc(key->n + 1); if (!kept[at].key) die_oom();
  memcpy(kept[at].key, key->p, key->n); kept[at].n = key->n; kept[at].held = held; kept[at].used = ++tick;
  memcpy(&kept[at].run, &f, sizeof f); current_code = at;
}

// ---- one run

static Str given;
static void finish(int state, const char *p, int64_t n) { answer(answer_fd, state, 0, p, n); _exit(0); }
static void trapped(int s) { (void)s; if (rt_fuel < 0) finish(OUT_OF_FUEL, "", 0); finish(CRASHED, "the code stopped itself", 23); }
static void out_of_room(void) { memory_left = INT64_MAX; finish(OUT_OF_MEMORY, "", 0); }
void rt_eval_taken(void) { if (!rt_take_ok()) finish(CRASHED, "the values cannot be read", 25); }
void rt_eval_give(void) { finish(DONE, sb, sn); }
static void run_code(int out, Str *values, int64_t max, int64_t fuel) {
  close(client); answer_fd = out;
  signal(SIGPIPE, SIG_DFL); signal(SIGILL, trapped); signal(SIGTRAP, trapped);
  given = *values; rt_take_from(&given, max);
  if (!lock_run()) finish(NO_SANDBOX, "", 0);
  sn = 0; sc = 0; sb = 0; rt_fuel = fuel; memory_left = max;
  jmp_buf failed; catcher = &failed;
  if (!setjmp(failed)) kept[current_code].run();
  finish(CRASHED, why_failed, strlen(why_failed));
}
void rt_worker_run(Str *values, int64_t max, int64_t fuel, int64_t timeout) {
  if (current_code < 0) return;
  timer(0);
  int p[2]; if (pipe(p)) _exit(1);
  int64_t start = rt_clock_mono(), end = start + timeout; if (end < start) end = INT64_MAX;
  pid_t child = fork();
  if (child < 0) { close(p[0]); close(p[1]); answer(client, CRASHED, 0, "no process is left", 18); return; }
  if (!child) {
    // It ends with the worker, and when its time is over.
#ifdef __linux__
    prctl(PR_SET_PDEATHSIG, SIGKILL);
#endif
    signal(SIGALRM, SIG_DFL); timer(timeout + 1000000000);
    close(p[0]); run_code(p[1], values, max, fuel); }
  close(p[1]);
  int64_t most = (max > 1 << 16 ? max : 1 << 16) + (int64_t)sizeof(Answer), n = 0, room = 0; char *b = 0; int slow = 0;
  while (n < most) {
    int64_t left = end - rt_clock_mono(); if (left <= 0) { slow = 1; break; }
    struct pollfd w = {p[0], POLLIN, 0}; int64_t ms = left / 1000000 + 1;
    if (poll(&w, 1, ms > 1000000000 ? 1000000000 : ms) <= 0) continue;
    if (n == room) { room = room ? room * 2 : 4096; if (room > most) room = most; b = realloc(b, room); if (!b) die_oom(); }
    ssize_t k = read(p[0], b + n, room - n);
    if (k < 0 && errno == EINTR) continue;
    if (k <= 0) break;
    n += k;
  }
  close(p[0]);
  if (slow) { answer(client, TIMED_OUT, 0, "", 0); _exit(0); }
  // A run that has answered ends by itself.
  timer(1000000000);
  int st = 0; while (waitpid(child, &st, 0) < 0 && errno == EINTR) {}
  Answer a; int whole = n >= (int64_t)sizeof a;
  if (whole) { memcpy(&a, b, sizeof a); whole = a.n == n - (int64_t)sizeof a && a.state >= DONE && a.state <= NO_SANDBOX; }
  timer(0);
  if (whole) send_all(client, b, n) || (_exit(1), 0);
  else if (WIFSIGNALED(st) && (WTERMSIG(st) == SIGSEGV || WTERMSIG(st) == SIGBUS)) answer(client, CRASHED, 0, "the calls are too deep", 22);
  else answer(client, CRASHED, 0, "the code crashed", 16);
  free(b);
}
