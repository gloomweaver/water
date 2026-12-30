// The runtime for WebAssembly: rt.c without the operating system, and what replaces it. A capability asks the host, which runs the
// module and decides what is there. Files, for example, may only be in its memory.
#include "wasm.h"
#include "rt.c"

enum { ARG, ENV, STDIN, READ, WRITE, OPEN, READ_PART, WRITE_PART, CLOSE, LIST, INFO, MAKE_DIR, REMOVE, RENAME, ARGC };
enum { NO_FILE = 2, IO = 5, BAD_FILE = 9, DENIED = 13, EXISTS = 17, NOT_DIR = 20, IS_DIR = 21, INVALID = 22, FULL = 28, MISSING = 38, NOT_EMPTY = 39 };
static void ct_fail(const char *pos, const char *msg, int64_t n) { (void)pos; (void)msg; (void)n; }  // there is no compile time here
static int last_errno; static const char *last_msg;
static void fail_with(int e, const char *msg) { last_errno = e; last_msg = msg; }
static int64_t ask(int what, Str *a, Str *b, int64_t n) {
  int64_t r = host_call(what, a ? ADDR(a->p) : 0, a ? (int32_t)a->n : 0, b ? ADDR(b->p) : 0, b ? (int32_t)b->n : 0, n);
  fail_with(r < 0 ? (int)-r : 0, 0); return r;
}
// The same for something that gives a text
static int64_t ask_text(Str *o, int what, Str *a, int64_t n) {
  *o = (Str){"", 0, 0}; int64_t r = ask(what, a, 0, n);
  if (r > 0) { *o = new_str(r); host_take(ADDR(o->p)); }
  return r;
}
static int bad_max(Str *o, int64_t max) { *o = (Str){"", 0, 0}; if (max > 0) return 0; fail_with(INVALID, "the size of a read must be at least 1"); return 1; }
static void text(Str *o, const char *s) { Str t = {(char *)s, (int64_t)strlen(s), 0}; rt_str_copy(o, &t); }

void rt_exit(int64_t code) { exit((int)code); }
void rt_panic_at(Str *at, Str *s) { char *c = malloc(at->n + 1); if (!c) die_oom(); memcpy(c, at->p, at->n); c[at->n] = 0; rt_panic(c, s); }
int64_t rt_failed(void) { return last_errno != 0; }
int64_t rt_error_kind(void) {  // in the order of `KINDS` in the prelude
  switch (last_errno) { case DENIED: return 1; case NO_FILE: return 2; case EXISTS: case NOT_EMPTY: return 3; case BAD_FILE: return 6; default: return 0; }
}
void rt_last_error(Str *o) {
  const char *m = last_msg; last_msg = 0;
  if (!m) switch (last_errno) {
    case 0: *o = (Str){"", 0, 0}; return;
    case NO_FILE: m = "No such file or directory"; break;
    case BAD_FILE: m = "Bad file descriptor"; break;
    case DENIED: m = "Permission denied"; break;
    case EXISTS: m = "File exists"; break;
    case NOT_DIR: m = "Not a directory"; break;
    case IS_DIR: m = "Is a directory"; break;
    case INVALID: m = "Invalid argument"; break;
    case FULL: m = "No space left on device"; break;
    case NOT_EMPTY: m = "Directory not empty"; break;
    default: m = "Input/output error";
  }
  text(o, m);
}

// ---- Stdio, Clock, Rand and Env

int64_t rt_io_read_line(Str *o) { fflush(stdout); int64_t r = ask_text(o, STDIN, 0, 0); if (r <= 0) return 0; if (o->p[o->n - 1] == '\n') o->n--; return 1; }
void rt_io_read(Str *o, int64_t max) { fflush(stdout); if (!bad_max(o, max)) ask_text(o, STDIN, 0, max); }
void rt_io_write(Str *s) { fail_with(0, 0); fwrite(s->p, 1, s->n, stdout); }
int64_t rt_clock_mono(void) { return host_clock(1); }
int64_t rt_clock_now(void) { return host_clock(0); }
#ifndef ALONE
void rt_clock_sleep(int64_t ns) { fflush(stdout); for (int64_t end = host_clock(1) + ns; host_clock(1) < end;) {} }
#endif
uint64_t rt_random(void) { return (uint64_t)host_random(); }
int64_t rt_env_argc(void) { return ask(ARGC, 0, 0, 0) + 1; }  // the first one is the program
void rt_env_arg(Str *o, int64_t i) { if (i) ask_text(o, ARG, 0, i - 1); else text(o, "program"); }
void rt_env_program(Str *o) { *o = (Str){"", 0, 0}; }
void rt_env_platform(Str *o) { text(o, "browser-wasm32"); }
int64_t rt_env_cores(void) { return 1; }
int64_t rt_env_has(Str *k) { return ask(ENV, k, 0, 0) >= 0; }
void rt_env_get(Str *o, Str *k) { ask_text(o, ENV, k, 0); }
double rt_parse_f64(Str *s) {
  double d = host_parse(ADDR(s->p), (int32_t)s->n); uint64_t bits; memcpy(&bits, &d, 8);
  fail_with(d != d && bits & 1 ? INVALID : 0, 0); return d;
}

// ---- Fs

// There are no links here, so the text of a path says all, and the limit has looked at that.
void rt_fs_enter(Str *root, Str *full, int64_t second) { (void)root; (void)full; (void)second; }
void rt_fs_leave(void) {}
int64_t rt_fs_system(int64_t *cap, int64_t limit, int64_t native) { while (cap[1] == limit) cap = *(int64_t **)cap[0]; return cap[1] == native; }
void rt_cwd(Str *o) { text(o, "/"); }
void rt_fs_read(Str *o, Str *path) { ask_text(o, READ, path, 0); }
void rt_fs_map(Str *o, Str *path) { rt_fs_read(o, path); }
void rt_fs_write(Str *path, Str *data) { ask(WRITE, path, data, 0); }
int64_t rt_file_open(Str *path, int64_t how) { int64_t r = ask(OPEN, path, 0, how); return r < 0 ? 0 : r; }
void rt_file_read(Str *o, int64_t id, int64_t max) { if (!bad_max(o, max) && ask_text(o, READ_PART, 0, id << 24 | (max > 1 << 20 ? 1 << 20 : max)) == -BAD_FILE) last_msg = "the file is closed"; }
int64_t rt_file_next(Str *s, int64_t id, int64_t keep, int64_t max) {  // keeps the end of `s` from `keep` on, and adds what is next
  if (max < 1) { fail_with(INVALID, "the size of a read must be at least 1"); return 0; }
  if (keep < 0 || keep > s->n) { fail_with(INVALID, "there is nothing to keep at that position"); return 0; }
  Str more, all, rest = {s->p + keep, s->n - keep, 0}; rt_file_read(&more, id, max); if (last_errno) return 0;
  int64_t n = more.n; rt_str_concat(&all, &rest, &more); rt_str_drop(&more); rt_str_drop(s); *s = all; return n;
}
void rt_file_write(int64_t id, Str *data) { if (ask(WRITE_PART, data, 0, id) == -BAD_FILE) last_msg = "the file is closed"; }
void rt_net_close(int64_t id, int64_t kind) { (void)kind; ask(CLOSE, 0, 0, id); }
void rt_dir_list(Str *o, Str *path) { ask_text(o, LIST, path, 0); }
// Names with a zero after each, and a letter before it for what it is
void rt_dir_entries(Str *o, Str *path) {
  *o = (Str){"", 0, 0}; Str names; if (ask_text(&names, LIST, path, 0) < 0) return;
  for (int64_t i = 0, n; i < names.n; i += n) {
    n = (int64_t)strlen(names.p + i) + 1; Str name = {names.p + i, n - 1, 0}, slash = {"/", 1, 0}, *parts[] = {path, &slash, &name}, full, line;
    rt_str_join(&full, parts, 3); line = (Str){ask(INFO, &full, 0, 0) == 0 ? "d" : "f", 1, 0}; rt_str_drop(&full);
    rt_str_append(o, &line); line = (Str){names.p + i, n, 0}; rt_str_append(o, &line);
  }
  rt_str_drop(&names); fail_with(0, 0);
}
static int64_t info, info_time;  // the size, or -1 for a folder, and the milliseconds since 1970
void rt_path_stat(Str *path) { info_time = ask(INFO, path, 0, 1); int64_t r = ask(INFO, path, 0, 0); info = r < 0 ? 0 : r - 1; }
int64_t rt_stream(int64_t n) { (void)n; info = 0; return 0; }  // whether it is a terminal
int64_t rt_path_size(void) { return info < 0 ? 0 : info; }
int64_t rt_path_kind(void) { return info < 0 ? 'd' : 'f'; }
int64_t rt_path_time(int64_t which) { return which ? 0 : info_time * 1000000; }
// Nothing here says whether two paths are one file.
int64_t rt_path_device(void) { return 0; }
int64_t rt_path_inode(void) { return 0; }
void rt_path_real(Str *o, Str *path) { *o = (Str){"", 0, 0}; if (ask(INFO, path, 0, 0) >= 0) rt_str_copy(o, path); }
void rt_path_make_dir(Str *path) { ask(MAKE_DIR, path, 0, 0); }
void rt_path_remove(Str *path) { ask(REMOVE, path, 0, 0); }
void rt_path_rename(Str *from, Str *to) { ask(RENAME, from, to, 0); }

// ---- what a page cannot give

static void missing(const char *msg) { fail_with(MISSING, msg); }
#define NO_NET missing("there is no network for programs in WebAssembly yet")
#define NO_PROC missing("a program in WebAssembly cannot start others")
int64_t rt_net_connect(Str *host, int64_t port, int64_t ns) { (void)host; (void)port; (void)ns; NO_NET; return 0; }
int64_t rt_net_listen(Str *host, int64_t port) { (void)host; (void)port; NO_NET; return 0; }
int64_t rt_net_accept(int64_t id, int64_t ns) { (void)id; (void)ns; NO_NET; return 0; }
void rt_net_read(Str *o, int64_t id, int64_t max) { (void)id; (void)max; *o = (Str){"", 0, 0}; NO_NET; }
void rt_net_write(int64_t id, Str *data) { (void)id; (void)data; NO_NET; }
void rt_net_finish(int64_t id) { (void)id; }
int64_t rt_net_port(int64_t id, int64_t kind) { (void)id; (void)kind; return 0; }
void rt_net_peer(Str *o, int64_t id) { (void)id; *o = (Str){"", 0, 0}; }
int64_t rt_udp_open(Str *host, int64_t port) { (void)host; (void)port; NO_NET; return 0; }
void rt_udp_send(int64_t id, Str *host, int64_t port, Str *data) { (void)id; (void)host; (void)port; (void)data; NO_NET; }
void rt_udp_recv(Str *o, int64_t id, int64_t ns) { (void)id; (void)ns; *o = (Str){"", 0, 0}; NO_NET; }
void rt_udp_host(Str *o) { *o = (Str){"", 0, 0}; }
int64_t rt_udp_port(void) { return -1; }
int64_t rt_process(Str *words, int64_t count, Str *input, int64_t capture, Str *out, Str *err) {
  (void)words; (void)count; (void)input;
  if (capture) { *out = (Str){"", 0, 0}; *err = (Str){"", 0, 0}; }
  NO_PROC; return 0;
}
int64_t rt_child_start(Str *words, int64_t count) { (void)words; (void)count; NO_PROC; return 0; }
void rt_child_send(int64_t id, Str *data) { (void)id; (void)data; NO_PROC; }
int64_t rt_child_receive(int64_t id, int64_t max, int64_t ns, Str *out) { (void)id; (void)max; (void)ns; (void)out; NO_PROC; return 0; }
int64_t rt_child_stop(int64_t id) { (void)id; return 0; }
#ifndef ALONE
typedef struct Scope Scope;
Scope *rt_scope_new(void) { return 0; }
void rt_scope_end(Scope *s) { (void)s; }
void rt_spawn(Scope *s, void (*run)(Fn *), Fn *f) { (void)s; (void)run; (void)f; fflush(stdout); fputs("tasks do not run in WebAssembly yet\n", stderr); exit(101); }
#endif
// The host gives a program nothing else than the functions in wasm.h, so there is nothing to lock.
void rt_lock(const char *rules) { (void)rules; }

#ifndef ALONE
extern int water_main(void);
__attribute__((export_name("main"))) int32_t start(void) { int r = water_main(); fflush(stdout); return r; }
#endif
