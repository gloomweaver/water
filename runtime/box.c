// SPDX-License-Identifier: MIT-0

// `ffi.run` of `Ffi.Sandbox`. A program that uses it starts one more process before the lockdown and before `main`: the keeper, a copy of the
// program without any of its data. The keeper makes a copy of itself for each run, which locks itself, gets the value, runs the function and sends
// the result back. The keeper ends a run that takes too long. Everything that comes out of a run is read as if an attacker wrote it.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <dlfcn.h>
#include <libproc.h>
int sandbox_init(const char *profile, uint64_t flags, char **error);
#else
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#endif
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif

typedef struct { char *p; int64_t n; char *own; } Str;
void rt_str_out(Str *o, Str *a);
void rt_block(int on);
void rt_forget(void);
extern void (*rt_no_room)(void);

enum { DONE, OUT_OF_MEMORY, TIMED_OUT, CRASHED, NO_SANDBOX };
typedef struct { int64_t state, n; } Answer;
// How a run ended that did not answer: `state`, and the signal or the code of its process
typedef struct { int32_t state, by_signal, code; } End;
typedef struct { void (*run)(void); void *code; int64_t bytes, memory, time; } Job;
enum { MOST = 256 };
static int64_t now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ll + t.tv_nsec; }
static int64_t later(int64_t ns) { int64_t t = now(); return ns > INT64_MAX - t ? INT64_MAX : t + ns; }
static int until(int64_t end) { int64_t left = end - now(); return left <= 0 ? 0 : left / 1000000 >= 1000000000 ? 1000000000 : (int)(left / 1000000) + 1; }

// ---- a run

static int back = -1; static Job job; static Str value;
static int all_of(int fd, void *p, int64_t n, int out) {
  for (char *b = p; n > 0;) { ssize_t k = out ? write(fd, b, n) : read(fd, b, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) return 0; b += k; n -= k; }
  return 1;
}
static _Noreturn void say(int state, const char *p, int64_t n) {
  Answer a = {state, n}; if (all_of(back, &a, sizeof a, 1)) all_of(back, (void *)p, n, 1);
  _exit(0);
}
static void no_room(void) { say(OUT_OF_MEMORY, "", 0); }
void *rt_box_code(void) { return job.code; }
void rt_box_value(Str *o) { *o = (Str){value.p, value.n, 0}; }
void rt_box_give(Str *s) { say(DONE, s->p, s->n); }
void rt_box_crashed(Str *s) { say(CRASHED, s->p, s->n); }

#ifdef __linux__
#if defined(__x86_64__)
#define ARCH AUDIT_ARCH_X86_64
#else
#define ARCH AUDIT_ARCH_AARCH64
#endif
// What is not here fails. There are no files, no network, no other processes or threads, and memory never becomes executable.
static const int CALLS[] = {SYS_read, SYS_write, SYS_close, SYS_lseek, SYS_fstat, SYS_exit, SYS_exit_group, SYS_munmap, SYS_mremap, SYS_madvise, SYS_brk, SYS_futex, SYS_rt_sigreturn,
  SYS_rt_sigprocmask, SYS_rt_sigaction, SYS_sigaltstack, SYS_clock_gettime, SYS_clock_getres, SYS_clock_nanosleep, SYS_nanosleep, SYS_restart_syscall, SYS_gettimeofday, SYS_getpid,
  SYS_gettid, SYS_getuid, SYS_geteuid, SYS_getgid, SYS_getegid, SYS_getrandom, SYS_sched_yield};
static int lock(void) {
  struct sock_filter f[128]; int n = 0;
#define OP(code, k, yes, no) f[n++] = (struct sock_filter)BPF_JUMP(code, k, yes, no)
#define RET(k) OP(BPF_RET | BPF_K, k, 0, 0)
#define LOAD(at) OP(BPF_LD | BPF_W | BPF_ABS, at, 0, 0)
  LOAD(offsetof(struct seccomp_data, arch)); OP(BPF_JMP | BPF_JEQ | BPF_K, ARCH, 1, 0); RET(SECCOMP_RET_KILL_PROCESS);
  LOAD(offsetof(struct seccomp_data, nr));
#ifdef __x86_64__
  OP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1); RET(SECCOMP_RET_KILL_PROCESS);
#endif
  for (size_t i = 0; i < sizeof CALLS / sizeof *CALLS; i++) { OP(BPF_JMP | BPF_JEQ | BPF_K, CALLS[i], 0, 1); RET(SECCOMP_RET_ALLOW); }
  for (int k = 0; k < 2; k++) {
    OP(BPF_JMP | BPF_JEQ | BPF_K, k ? SYS_mprotect : SYS_mmap, 0, 4);
    LOAD(offsetof(struct seccomp_data, args) + 16); OP(BPF_JMP | BPF_JSET | BPF_K, PROT_EXEC, 0, 1); RET(SECCOMP_RET_ERRNO | EACCES); RET(SECCOMP_RET_ALLOW);
  }
  // `abort` sends a signal to its own process.
  OP(BPF_JMP | BPF_JEQ | BPF_K, SYS_tgkill, 0, 3);
  LOAD(offsetof(struct seccomp_data, args)); OP(BPF_JMP | BPF_JEQ | BPF_K, getpid(), 0, 1); RET(SECCOMP_RET_ALLOW);
  RET(SECCOMP_RET_ERRNO | EPERM);
  struct sock_fprog all = {n, f};
  return !prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) && !prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &all);
}
// The bytes of memory that this process can change
static int64_t used_now(void) {
  char b[4096]; int fd = open("/proc/self/status", O_RDONLY); if (fd < 0) return -1;
  ssize_t n = read(fd, b, sizeof b - 1); close(fd); if (n <= 0) return -1;
  b[n] = 0; char *at = strstr(b, "VmData:"); return at ? strtoll(at + 7, 0, 10) * 1024 : -1;
}
#else
// A second sandbox cannot go into another one, so inside of one there is none for this.
// `deny default` alone still lets a process read the arguments and the environment of others.
static const char RULES[] = "(version 1)(deny default)(deny process-info*)(deny sysctl*)";
static void *rules; static int (*apply)(void *);
// Reading the rules takes 5 ms, so the keeper does it once. Without these functions of the system, each run reads them.
static void read_rules(void) {
  void *lib = dlopen("/usr/lib/libsandbox.1.dylib", RTLD_NOW); if (!lib) return;
  void *(*compile)(const char *, void *, char **) = (void *(*)(const char *, void *, char **))dlsym(lib, "sandbox_compile_string");
  apply = (int (*)(void *))dlsym(lib, "sandbox_apply"); char *why = 0;
  if (compile && apply) rules = compile(RULES, 0, &why);
}
static int lock(void) { char *why = 0; return rules ? !apply(rules) : !sandbox_init(RULES, 0, &why); }
static int64_t used_by(pid_t p) { struct rusage_info_v2 r; return proc_pid_rusage(p, RUSAGE_INFO_V2, (rusage_info_t *)&r) ? -1 : (int64_t)r.ri_phys_footprint; }
static int64_t used_now(void) { return used_by(getpid()); }
#endif
static int64_t used;  // by the keeper
// The most that the process of a run may use. The value and what it is built from do not count as memory of the function.
static int64_t room_of(const Job *j) { int64_t more = 2 * j->bytes + (1 << 18); return j->memory > (1ll << 46) - more ? 1ll << 46 : used + j->memory + more; }

static _Noreturn void run(void) {
  signal(SIGCHLD, SIG_DFL); signal(SIGPIPE, SIG_DFL);
#ifdef __linux__
  prctl(PR_SET_PDEATHSIG, SIGKILL);
  int64_t most = room_of(&job); if (setrlimit(RLIMIT_DATA, &(struct rlimit){most, most})) say(NO_SANDBOX, "", 0);
#endif
  int64_t s = job.time / 1000000000 + 2; setrlimit(RLIMIT_CPU, &(struct rlimit){s, s});
  setrlimit(RLIMIT_FSIZE, &(struct rlimit){0, 0});
  if (used < 0 || !lock()) say(NO_SANDBOX, "", 0);
  rt_no_room = no_room;
  value.n = job.bytes; value.p = malloc(value.n + 1); if (!value.p) no_room();
  if (!all_of(back, value.p, value.n, 0)) _exit(0);
  job.run(); _exit(0);
}

// ---- the keeper

static struct { pid_t pid; int tell; int64_t end, most; int why; } runs[MOST]; static int count, woken[2];
static void child_ended(int s) { (void)s; int e = errno; if (write(woken[1], "", 1) < 0) {} errno = e; }
static void tell(int fd, End e) { if (write(fd, &e, sizeof e) < 0) {} close(fd); }
static void start(int control) {
  Job j; char room[CMSG_SPACE(2 * sizeof(int))]; int fds[2];
  struct iovec v = {&j, sizeof j}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = room, .msg_controllen = sizeof room};
  ssize_t k = recvmsg(control, &m, MSG_WAITALL);
  if (k < 0 && errno == EINTR) return;
  if (k <= 0) { for (int i = 0; i < count; i++) kill(runs[i].pid, SIGKILL); _exit(0); }
  struct cmsghdr *c = CMSG_FIRSTHDR(&m); if (!c || c->cmsg_type != SCM_RIGHTS || c->cmsg_len != CMSG_LEN(sizeof fds)) _exit(1);
  memcpy(fds, CMSG_DATA(c), sizeof fds);
  if (k != sizeof j || count == MOST) { close(fds[0]); tell(fds[1], (End){CRASHED, 0, 0}); return; }
  // The other side closes its copies once it knows that they are here. macOS can lose a socket that nobody else has open.
  if (write(fds[1], "", 1) != 1) { close(fds[0]); close(fds[1]); return; }
  int64_t end = later(j.time); pid_t p = fork();
  if (!p) { close(control); close(woken[0]); close(woken[1]); close(fds[1]); for (int i = 0; i < count; i++) close(runs[i].tell); back = fds[0]; job = j; run(); }
  close(fds[0]);
  if (p < 0) { tell(fds[1], (End){CRASHED, 0, 0}); return; }
  runs[count].pid = p; runs[count].tell = fds[1]; runs[count].end = end; runs[count].most = room_of(&j); runs[count++].why = 0;
}
static _Noreturn void keep(int control) {
  int null = open("/dev/null", O_RDWR); for (int i = 0; i < 3; i++) dup2(null, i);
  if (control != 3) { dup2(control, 3); control = 3; }
  // Nothing that the program had open stays open here.
  long most = sysconf(_SC_OPEN_MAX); if (most > 4096 || most < 0) most = 4096;
#ifdef __linux__
  if (syscall(436, 4, ~0u, 0))
#endif
  for (int i = 4; i < most; i++) close(i);
  // C code could look for the arguments and the environment, which may have secrets.
  rt_forget();
  if (pipe(woken)) _exit(1);
  fcntl(woken[0], F_SETFL, O_NONBLOCK); fcntl(woken[1], F_SETFL, O_NONBLOCK);
  signal(SIGPIPE, SIG_IGN); signal(SIGINT, SIG_IGN); signal(SIGHUP, SIG_IGN); signal(SIGCHLD, child_ended);
  setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0});
  struct rlimit deep;
  if (!getrlimit(RLIMIT_STACK, &deep) && deep.rlim_cur > 8 << 20) { deep.rlim_cur = 8 << 20; setrlimit(RLIMIT_STACK, &deep); }
#ifdef __APPLE__
  read_rules();
#endif
  used = used_now();
  while (1) {
    int64_t next = INT64_MAX; for (int i = 0; i < count; i++) if (!runs[i].why && runs[i].end < next) next = runs[i].end;
#ifdef __APPLE__
    // macOS has no limit for the memory of a process, so the keeper looks.
    if (count) { int64_t soon = later(2000000); if (soon < next) next = soon; }
#endif
    struct pollfd p[2] = {{control, POLLIN, 0}, {woken[0], POLLIN, 0}};
    int r = poll(p, 2, next == INT64_MAX ? -1 : until(next)); char b[64];
    while (read(woken[0], b, sizeof b) > 0) {}
    for (int st; count;) {
      pid_t q = waitpid(-1, &st, WNOHANG); if (q <= 0) break;
      int i = 0; while (i < count && runs[i].pid != q) i++;
      if (i == count) continue;
      int sig = WIFSIGNALED(st); tell(runs[i].tell, (End){runs[i].why ? runs[i].why : CRASHED, sig, sig ? WTERMSIG(st) : WEXITSTATUS(st)}); runs[i] = runs[--count];
    }
    int64_t t = now();
    for (int i = 0; i < count; i++) {
      if (runs[i].why) continue;
      if (t >= runs[i].end) runs[i].why = TIMED_OUT;
#ifdef __APPLE__
      else if (used_by(runs[i].pid) > runs[i].most) runs[i].why = OUT_OF_MEMORY;
#endif
      if (runs[i].why) kill(runs[i].pid, SIGKILL);
    }
    if (r > 0 && p[0].revents) start(control);
  }
}

// ---- the program

static int control = -1, busy;
static pthread_mutex_t door = PTHREAD_MUTEX_INITIALIZER, sending = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t freed = PTHREAD_COND_INITIALIZER;
static int pair(int s[2]) {
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) return 0;
  for (int i = 0; i < 2; i++) {
    fcntl(s[i], F_SETFD, FD_CLOEXEC);
#ifdef SO_NOSIGPIPE
    setsockopt(s[i], SOL_SOCKET, SO_NOSIGPIPE, &(int){1}, sizeof(int));
#endif
  }
  return 1;
}
void rt_box_start(void) {
  int s[2]; if (!pair(s)) return;
  pid_t p = fork();
  if (p < 0) { close(s[0]); close(s[1]); return; }
  if (!p) {
    // Its parent ends at once, so that this program never sees it among its own children.
    pid_t q = fork(); if (q) _exit(q < 0);
    close(s[0]); keep(s[1]);
  }
  while (waitpid(p, 0, 0) < 0 && errno == EINTR) {}
  close(s[1]); control = s[0];
}
// Sends or receives all of it before `end`. 1 for success, 0 when the time is over, -1 when the other side is gone.
static int move(int fd, void *at, int64_t n, int64_t end, int out) {
  for (char *b = at; n > 0;) {
    ssize_t k = out ? send(fd, b, n, MSG_NOSIGNAL | MSG_DONTWAIT) : recv(fd, b, n, MSG_DONTWAIT);
    if (k > 0) { b += k; n -= k; continue; }
    if (!k || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) return -1;
    int ms = until(end); if (!ms) return 0;
    struct pollfd p = {fd, out ? POLLOUT : POLLIN, 0}; poll(&p, 1, ms);
  }
  return 1;
}
static int64_t with(int s[2], int ends[2], Job *j, Str *bytes, Str *out, char said[], size_t room) {
  char box[CMSG_SPACE(2 * sizeof(int))] = {0}; int give[2] = {s[1], ends[1]};
  struct iovec v = {j, sizeof *j}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = box, .msg_controllen = sizeof box};
  struct cmsghdr *c = CMSG_FIRSTHDR(&m); c->cmsg_level = SOL_SOCKET; c->cmsg_type = SCM_RIGHTS; c->cmsg_len = CMSG_LEN(sizeof give);
  memcpy(CMSG_DATA(c), give, sizeof give);
  pthread_mutex_lock(&sending); ssize_t k; while ((k = sendmsg(control, &m, MSG_NOSIGNAL)) < 0 && errno == EINTR) {} pthread_mutex_unlock(&sending);
  // The keeper keeps the time. This is for one that does not answer at all.
  int64_t end = later(j->time > INT64_MAX - 5000000000 ? INT64_MAX : j->time + 5000000000); char here;
  int ok = k == sizeof *j ? move(ends[0], &here, 1, end, 0) : -1;
  close(s[1]); close(ends[1]); s[1] = ends[1] = -1;
  if (ok != 1) return NO_SANDBOX;
  Answer a; move(s[0], bytes->p, bytes->n, end, 1);
  // One that ends early may still have answered.
  ok = move(s[0], &a, sizeof a, end, 0);
  if (ok == 1 && a.state >= DONE && a.state <= NO_SANDBOX && a.n >= 0 && a.n <= (j->memory > 1 << 16 ? j->memory : 1 << 16)) {
    out->p = malloc(a.n + 1); if (!out->p) return OUT_OF_MEMORY;
    if (move(s[0], out->p, a.n, end, 0) == 1) { out->n = a.n; return a.state; }
  }
  close(s[0]); s[0] = -1; End e; if (move(ends[0], &e, sizeof e, end, 0) != 1) return TIMED_OUT;
  if (e.state != CRASHED) return e.state;
  if (e.by_signal) snprintf(said, room, "stopped by signal %d (%s)", e.code, strsignal(e.code)); else snprintf(said, room, "the code ended its process with the code %d", e.code);
  return CRASHED;
}
// Runs the function `code`, which `run` calls with the value from `bytes`. The result is one of the states, and `o` is what came back, or what went wrong.
int64_t rt_box_run(void *code, void (*run)(void), Str *bytes, int64_t memory, int64_t time, Str *o) {
  if (memory < 1) return OUT_OF_MEMORY;
  if (time < 1) return TIMED_OUT;
  if (control < 0) return NO_SANDBOX;
  long cores = sysconf(_SC_NPROCESSORS_ONLN); if (cores < 1) cores = 1; if (cores > MOST) cores = MOST;
  Job j = {run, code, bytes->n, memory, time}; Str out = {0}; char said[200] = ""; int s[2] = {-1, -1}, ends[2] = {-1, -1};
  rt_block(1);
  pthread_mutex_lock(&door); while (busy >= cores) pthread_cond_wait(&freed, &door); busy++; pthread_mutex_unlock(&door);
  int64_t state = pair(s) && pair(ends) ? with(s, ends, &j, bytes, &out, said, sizeof said) : NO_SANDBOX;
  for (int i = 0; i < 2; i++) { if (s[i] >= 0) close(s[i]); if (ends[i] >= 0) close(ends[i]); }
  pthread_mutex_lock(&door); busy--; pthread_cond_signal(&freed); pthread_mutex_unlock(&door);
  rt_block(0);
  Str t = *said ? (Str){said, (int64_t)strlen(said), 0} : out; if (t.p) rt_str_out(o, &t);
  free(out.p); return state;
}
