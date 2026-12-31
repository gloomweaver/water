// SPDX-License-Identifier: MIT-0

// The end of `water-cranelift`. With `run`, for `water i`, it makes machine code of IR in memory and runs that, with the runtime around it. Otherwise
// it writes an object file. With `repl EVAL` it is the session of `water i`. This file is compiled as the end of `rt.c`.
#include <dlfcn.h>
void rt_eval_start(void);
const void *water_load(const char *ir, size_t n, int lazy);
int water_object(int n, char **args);

// All of a file. The end has a zero that does not count.
static char *whole_file(const char *path, size_t *n) {
  FILE *f = fopen(path, "rb"); if (!f) { fprintf(stderr, "cannot read %s: %s\n", path, strerror(errno)); exit(1); }
  size_t room = 1 << 16; char *b = malloc(room); *n = 0;
  for (size_t k; b && (k = fread(b + *n, 1, room - *n - 1, f)) > 0;) if ((*n += k) == room - 1) b = realloc(b, room *= 2);
  if (!b) die_oom();
  fclose(f); b[*n] = 0; return b;
}
static void open_library(const char *path) { if (!dlopen(path, RTLD_NOW | RTLD_GLOBAL)) { fprintf(stderr, "%s\n", dlerror()); exit(1); } }

// Code for `eval` runs in a program that `water i` makes from the libraries for `eval`, and only if it has to.
static const char *eval_file;
void water_eval_main(int control) {
  char text[16]; snprintf(text, sizeof text, "%d", control);
  fcntl(control, F_SETFD, 0);
  // In a session, the compiler makes that program before the first code that needs it runs.
  char b; while (recv(control, &b, 1, MSG_PEEK) < 0 && errno == EINTR) {}
  if (eval_file) execl(eval_file, eval_file, text, (char *)0);
}

// ---- the session of `water i` without a file

// Every input runs in a copy of this process, made with `fork`. If it ends well, the copy goes on as the session, and this process ends. If it
// crashes, or somebody stops it, this process goes on, and everything is as it was before.
static void **kept; static int64_t kept_count;
// The place of a variable that outlasts its input
void *rt_repl_slot(int64_t i, int64_t size) {
  if (i >= kept_count) {
    int64_t n = 2 * i + 8; kept = realloc(kept, n * sizeof *kept); if (!kept) die_oom();
    memset(kept + kept_count, 0, (n - kept_count) * sizeof *kept); kept_count = n;
  }
  if (!kept[i] && !(kept[i] = calloc(1, size + 1))) die_oom();
  return kept[i];
}
// The input returned an error, which is on the screen already.
void rt_repl_failed(void) { fflush(stdout); _exit(1); }

// Without this, a copy could be made while another thread holds a lock.
static void wait_for_rest(void) {
  if (!cores) return;
  for (;;) {
    pthread_mutex_lock(&idle_lock);
    if (!active && watcher_rests && !any_ready()) return;
    pthread_mutex_unlock(&idle_lock); struct timespec t = {0, 200000}; nanosleep(&t, 0);
  }
}
// The threads for tasks are not in the copy. It starts its own when it needs them.
static void tasks_anew(void) {
  tasks_once = (pthread_once_t)PTHREAD_ONCE_INIT; pthread_mutex_init(&idle_lock, 0); pthread_cond_init(&watcher, 0);
  runner_count = active = resting = looking = poll_count = desc_count = vain = 0; poll_until = 0; watcher_rests = 0; cores = 0;
  asleep = near = polling = 0; poll_free = 0;
  for (Desc *d = all_descs; d; d = d->all) if (d->added) { d->added = 0; d->poll = 0; d->ready[0] = d->ready[1] = 1; }
}
static void stops_anew(void) {
  stops_once = (pthread_once_t)PTHREAD_ONCE_INIT; stop_signal = 0; stoppable = 0; server_count = 0; pthread_mutex_init(&server_lock, 0);
  for (int i = 0; i < 2; i++) { if (stop_pipe[i] >= 0) close(stop_pipe[i]); stop_pipe[i] = -1; for (int k = 0; k < 2; k++) { if (stop_fds[i][k] >= 0) close(stop_fds[i][k]); stop_fds[i][k] = -1; } }
}

static int host_in, host_out;
static int all_in(int fd, void *to, size_t n) { for (char *p = to; n;) { ssize_t k = read(fd, p, n); if (k < 0 && errno == EINTR) continue; if (k <= 0) return 0; p += k; n -= k; } return 1; }
static void answer_host(const char *text) {
  uint32_t n = strlen(text); char b[64]; memcpy(b, &n, 4); memcpy(b + 4, text, n);
  if (write(host_out, b, n + 4) < 0) exit(1);
}
static int cloned(int fd) { int to = fcntl(fd, F_DUPFD_CLOEXEC, 10); if (to < 0) { perror("water i"); exit(1); } return to; }
// The terminal belongs to the input that runs, so that Ctrl+C ends only that.
static void own_terminal(pid_t group) { signal(SIGTTOU, SIG_IGN); tcsetpgrp(0, group); signal(SIGTTOU, SIG_DFL); }

// What comes from `compiler/repl.water`: a text with its length before it. It has the libraries to open, one on each line, an empty line, and the
// program as IR. `L` before it is for the first one, which takes no variables and holds this process to its capabilities.
static int repl(void) {
  // The compiler put the real input and output there, because it talks to this program through the usual ones.
  host_in = cloned(0); host_out = cloned(1); int real_in = cloned(3), real_out = cloned(4); close(3); close(4);
  dup2(real_in, 0); dup2(real_out, 1); int screen = isatty(0); pid_t host = getpgrp();
  if (screen) { setpgid(0, 0); signal(SIGINT, SIG_IGN); } else { int none = open("/dev/null", O_RDONLY); dup2(none, 0); close(none); }
  rt_eval_start(); g_argc = 1;
  for (;;) {
    uint32_t n; if (!all_in(host_in, &n, 4)) return 0;
    char *b = malloc(n + 1); if (!b) die_oom();
    if (!all_in(host_in, b, n)) return 0;
    b[n] = 0; int first = *b == 'L', p[2]; char byte = 0; pid_t child = 0;
    if (!first) {
      fflush(stdout); wait_for_rest(); int threads = cores != 0;
      if (pipe(p)) { perror("water i"); return 1; }
      fcntl(p[0], F_SETFD, FD_CLOEXEC); fcntl(p[1], F_SETFD, FD_CLOEXEC);
      child = fork();
      if (threads && child) pthread_mutex_unlock(&idle_lock);
      if (child < 0) { fprintf(stderr, "cannot start the input: %s\n", strerror(errno)); close(p[0]); close(p[1]); free(b); answer_host("exit 1"); continue; }
      if (child) {
        close(p[1]); free(b); ssize_t k; while ((k = read(p[0], &byte, 1)) < 0 && errno == EINTR) {}
        if (k == 1) _exit(0);
        close(p[0]); int st = 0; while (waitpid(child, &st, 0) < 0 && errno == EINTR) {}
        if (screen) own_terminal(host);
        char text[40]; snprintf(text, sizeof text, WIFSIGNALED(st) ? "signal %d" : "exit %d", WIFSIGNALED(st) ? WTERMSIG(st) : WEXITSTATUS(st));
        answer_host(text); continue;
      }
      close(p[0]); if (threads) tasks_anew();
      stops_anew();
      if (screen) { setpgid(0, 0); own_terminal(getpid()); signal(SIGINT, SIG_DFL); }
    }
    char *at = b + 1;
    while (*at && *at != '\n') { char *end = strchr(at, '\n'); *end = 0; open_library(at); at = end + 1; }
    const void *code = water_load(at + 1, b + n - at - 1, 1); if (!code) _exit(1);
    free(b); int (*run)(void); memcpy(&run, &code, sizeof run); run(); fflush(stdout);
    if (!first) {
      if (screen) { signal(SIGINT, SIG_IGN); own_terminal(host); }
      if (write(p[1], &byte, 1) < 0) _exit(1);
      close(p[1]);
    }
    answer_host("ok");
  }
}

// water-cranelift run [--lazy] [--once] [--eval FILE] [--lib FILE]... FILE.ir NAME [ARGS...]
// `--once` removes the file before the program starts.
int water_main(void) {
  int lazy = 0, once = 0, i = 1;
  if (g_argc == 3 && !strcmp(g_argv[1], "repl")) { eval_file = g_argv[2]; return repl(); }
  if (i < g_argc && !strcmp(g_argv[i], "run")) i++; else return water_object(g_argc - 1, g_argv + 1);
  for (; i < g_argc && !strncmp(g_argv[i], "--", 2); i++) {
    if (!strcmp(g_argv[i], "--lazy")) lazy = 1;
    else if (!strcmp(g_argv[i], "--once")) once = 1;
    else if (!strcmp(g_argv[i], "--eval") && i + 1 < g_argc) eval_file = g_argv[++i];
    else if (!strcmp(g_argv[i], "--lib") && i + 1 < g_argc) open_library(g_argv[++i]);
    else goto usage;
  }
  if (i + 1 >= g_argc) goto usage;
  size_t n; char *ir = whole_file(g_argv[i], &n);
  if (once) unlink(g_argv[i]);
  const void *at = water_load(ir, n, lazy); if (!at) return 1;
  free(ir); g_argv += i + 1; g_argc -= i + 1;
  int (*run)(void); memcpy(&run, &at, sizeof run); return run();
usage:
  fputs("usage: water-cranelift run [--lazy] [--once] [--eval FILE] [--lib FILE]... FILE.ir NAME [ARGS...]\n", stderr); return 2;
}
