// The runtime for WebAssembly: rt.c without the operating system, and what replaces it. A capability asks the host, which runs the
// module and decides what is there. Files, for example, may only be in its memory.
#include "wasm.h"
#include "rt.c"

enum { ARG, ENV, STDIN, READ, WRITE, OPEN, READ_PART, WRITE_PART, CLOSE, LIST, INFO, MAKE_DIR, REMOVE, RENAME, ARGC,
  CONNECT, CONNECT_TLS, LISTEN, ACCEPT, RECEIVE, SEND, FINISH, HANG_UP, PORT, PEER, START, TELL, HEAR, HALT };
enum { NO_FILE = 2, IO = 5, BAD_FILE = 9, LATER = 11, DENIED = 13, EXISTS = 17, NOT_DIR = 20, IS_DIR = 21, INVALID = 22, FULL = 28, MISSING = 38, NOT_EMPTY = 39, IN_USE = 98, REFUSED = 111 };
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
  switch (last_errno) { case DENIED: return 1; case NO_FILE: return 2; case EXISTS: case NOT_EMPTY: return 3; case REFUSED: return 5; case BAD_FILE: return 6; default: return 0; }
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
    case IN_USE: m = "Address already in use"; break;
    case REFUSED: m = "Connection refused"; break;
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
int64_t rt_file_at(Str *s, int64_t id, int64_t at, int64_t max) {  // the same from a position, as a text for the host
  if (at < 0) { fail_with(INVALID, "a position in a file must be at least 0"); return 0; }
  Str o; if (bad_max(&o, max)) return 0;
  char place[24]; snprintf(place, sizeof place, "%lld", (long long)at); Str a = {place, (int64_t)strlen(place), 0};
  if (ask_text(&o, READ_PART, &a, id << 24 | (max > 1 << 20 ? 1 << 20 : max)) == -BAD_FILE) last_msg = "the file is closed";
  if (last_errno) return 0;
  rt_str_drop(s); *s = o; return o.n;
}
void rt_file_write(int64_t id, Str *data) { if (ask(WRITE_PART, data, 0, id) == -BAD_FILE) last_msg = "the file is closed"; }
enum { FILE_ = 2 };
void rt_net_close(int64_t id, int64_t kind) { ask(kind == FILE_ ? CLOSE : HANG_UP, 0, 0, id); }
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
#ifdef ALONE
// The host stands for the network, too. What has nothing to give yet says LATER, and then other tasks run until something has changed.
// `park(0)` stands between `leave` and `back`.
static void park(void *what), leave(void), back(void);
static int64_t address(int what, Str *host, int64_t port) {
  int64_t r = ask(what, host, 0, port); if (r == -NO_FILE) last_msg = "Name or service not known"; return r < 0 ? 0 : r;
}
int64_t rt_net_connect(Str *host, int64_t port, int64_t ns) { (void)ns; return address(CONNECT, host, port); }
int64_t rt_tls_connect(Str *host, int64_t port, int64_t ns) { (void)ns; return address(CONNECT_TLS, host, port); }
int64_t rt_net_listen(Str *host, int64_t port) { return address(LISTEN, host, port); }
int64_t rt_net_accept(int64_t id, int64_t ns) {
  (void)ns; int64_t r; fflush(stdout); leave(); while ((r = ask(ACCEPT, 0, 0, id)) == -LATER) park(0); back(); return r < 0 ? 0 : r;
}
void rt_net_read(Str *o, int64_t id, int64_t max) {
  if (bad_max(o, max)) return;
  int64_t r, n = id << 24 | (max > 1 << 20 ? 1 << 20 : max);
  leave(); while ((r = ask_text(o, RECEIVE, 0, n)) == -LATER) park(0);
  back();
  if (r == -BAD_FILE) last_msg = "the connection is closed";
}
void rt_net_write(int64_t id, Str *data) { if (ask(SEND, data, 0, id) == -BAD_FILE) last_msg = "the connection is closed"; }
void rt_net_finish(int64_t id) { ask(FINISH, 0, 0, id); }
int64_t rt_net_port(int64_t id, int64_t kind) { (void)kind; int64_t r = ask(PORT, 0, 0, id); return r < 0 ? 0 : r; }
void rt_net_peer(Str *o, int64_t id) { ask_text(o, PEER, 0, id); }
#else
int64_t rt_net_connect(Str *host, int64_t port, int64_t ns) { (void)host; (void)port; (void)ns; NO_NET; return 0; }
int64_t rt_net_listen(Str *host, int64_t port) { (void)host; (void)port; NO_NET; return 0; }
int64_t rt_net_accept(int64_t id, int64_t ns) { (void)id; (void)ns; NO_NET; return 0; }
void rt_net_read(Str *o, int64_t id, int64_t max) { (void)id; (void)max; *o = (Str){"", 0, 0}; NO_NET; }
void rt_net_write(int64_t id, Str *data) { (void)id; (void)data; NO_NET; }
void rt_net_finish(int64_t id) { (void)id; }
int64_t rt_net_port(int64_t id, int64_t kind) { (void)id; (void)kind; return 0; }
void rt_net_peer(Str *o, int64_t id) { (void)id; *o = (Str){"", 0, 0}; }
#endif
int64_t rt_udp_open(Str *host, int64_t port) { (void)host; (void)port; NO_NET; return 0; }
void rt_udp_send(int64_t id, Str *host, int64_t port, Str *data) { (void)id; (void)host; (void)port; (void)data; NO_NET; }
void rt_udp_recv(Str *o, int64_t id, int64_t ns) { (void)id; (void)ns; *o = (Str){"", 0, 0}; NO_NET; }
void rt_udp_host(Str *o) { *o = (Str){"", 0, 0}; }
int64_t rt_udp_port(void) { return -1; }
int64_t rt_process(Str *words, int64_t count, Str *input, int64_t capture, Str *dir, Str *env, int64_t envs, Str *out, Str *err) {
  (void)words; (void)count; (void)input; (void)dir; (void)env; (void)envs;
  if (capture) { *out = (Str){"", 0, 0}; *err = (Str){"", 0, 0}; }
  NO_PROC; return 0;
}
// The compiler in the page starts the programs of macros. For anybody else the host has none.
static void no_child(int64_t r) { if (r == -MISSING) NO_PROC; }
int64_t rt_child_start(Str *words, int64_t count) { (void)count; int64_t r = ask(START, words, 0, 0); no_child(r); return r < 0 ? 0 : r; }
void rt_child_send(int64_t id, Str *data) { no_child(ask(TELL, data, 0, id)); }
int64_t rt_child_receive(int64_t id, int64_t max, int64_t ns, Str *out) {
  (void)ns; int64_t r = ask_text(out, HEAR, 0, id << 24 | (max > 1 << 20 ? 1 << 20 : max)); no_child(r); return r >= 0;
}
int64_t rt_child_stop(int64_t id) { int64_t r = ask(HALT, 0, 0, id); return r < 0 ? 0 : r; }
#ifdef ALONE
// ---- programs that the compiler runs: macros and compile-time code. Its messages come as input, and the answers go to a stream of their own.

enum { ANSWERS = 3 };
static void ct_start(void) { ct_fd = ANSWERS; }
static void ct_send(void) { uint32_t n = sn; host_write(ANSWERS, ADDR(&n), 4); host_write(ANSWERS, ADDR(sb), sn); }
static void ct_error(uint32_t f, uint32_t l, uint32_t c, const char *a, const char *b, int64_t n) {
  static char m[4200]; int k = snprintf(m, sizeof m, "%s%.*s", a, (int)(n > 4000 ? 4000 : n), b);
  sn = 0; w32(1); w32(f); w32(l); w32(c); put(m, k); ct_send(); fflush(stdout); exit(0);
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
static int read_all(char *p, size_t n) {
  while (n) { Str s; ask_text(&s, STDIN, 0, n); if (!s.n) return 0; memcpy(p, s.p, s.n); p += s.n; n -= s.n; rt_str_drop(&s); }
  return 1;
}
// Sends a tree to the compiler, which answers with another one. If it cannot, it stops this program.
static char *ct_ask(uint32_t what, Ast *a) {
  sn = 0; w32(what); encode(a); ct_send(); uint32_t len;
  if (!read_all((char *)&len, 4)) exit(1);
  char *b = malloc(len); if (!b) die_oom();
  if (!read_all(b, len)) exit(1);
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
void rt_start_in(Str *dir) { (void)dir; }
int rt_macro_serve(void **fns) {
  ct_start(); uint32_t len;
  while (read_all((char *)&len, 4)) {
    char *b = malloc(len), *p = b; if (!b) die_oom();
    if (!read_all(b, len)) return 1;
    uint32_t k = u32(&p); mark_ = u32(&p); call_mark = u32(&p); call_file = u32(&p); call_line = u32(&p); call_col = u32(&p);
    uint32_t n = u32(&p); Ast *a[8] = {0};
    for (uint32_t i = 0; i < n; i++) a[i] = decode(&p);
    if (p < b + len) read_types(&p, a[n - 1]);
    // Here a call has to have as many arguments as the function.
    void *f = fns[k]; Ast *r;
#define A Ast *
    switch (n) {
      case 0: r = ((A (*)(void))f)(); break;
      case 1: r = ((A (*)(A))f)(a[0]); break;
      case 2: r = ((A (*)(A, A))f)(a[0], a[1]); break;
      case 3: r = ((A (*)(A, A, A))f)(a[0], a[1], a[2]); break;
      case 4: r = ((A (*)(A, A, A, A))f)(a[0], a[1], a[2], a[3]); break;
      case 5: r = ((A (*)(A, A, A, A, A))f)(a[0], a[1], a[2], a[3], a[4]); break;
      case 6: r = ((A (*)(A, A, A, A, A, A))f)(a[0], a[1], a[2], a[3], a[4], a[5]); break;
      case 7: r = ((A (*)(A, A, A, A, A, A, A))f)(a[0], a[1], a[2], a[3], a[4], a[5], a[6]); break;
      default: r = ((A (*)(A, A, A, A, A, A, A, A))f)(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]);
    }
#undef A
    if (r->kind != BLOCK) { Ast *g = as_group(r); r = wrap(BLOCK, g); }
    sn = 0; w32(0); encode(r); ct_send(); free(b);
  }
  return 0;
}
void rt_ct_begin(void) { sn = 0; w32(0); }
void rt_ct_end(void) { ct_send(); }
// As in runtime/rt.c
typedef struct Kept { struct Kept *next; int64_t at; } Kept;
void *rt_ct_value(int64_t at, void (*compute)(void *), int64_t size) {
  static Kept *all;
  for (Kept *k = all; k; k = k->next) if (k->at == at) return k + 1;
  Arena *arena = rt_arena_set(0); Kept *k = malloc(sizeof *k + size); if (!k) die_oom();
  compute(k + 1); rt_arena_set(arena); k->at = at; k->next = all; all = k; return k + 1;
}
int rt_consts_serve(void (**fns)(void), int64_t n) {
  ct_start();
  for (int64_t i = 0; i < n; i++) { call_line = i; fns[i](); }
  return 0;
}
#else
static void ct_fail(const char *pos, const char *msg, int64_t n) { (void)pos; (void)msg; (void)n; }
#endif

#ifndef ALONE
typedef struct Scope Scope;
Scope *rt_scope_new(void) { return 0; }
Scope *rt_scope_threads(void) { return 0; }
void rt_scope_end(Scope *s) { (void)s; }
void rt_scope_most(Scope *s, const char *pos, int64_t n) { (void)s; (void)pos; (void)n; }
void rt_task_new(Chan **o, int64_t size, void (*drop)(void *)) { *o = 0; }  // `rt_spawn` ends the program
void rt_task_told(Chan **a) {}
void rt_task_give(Chan **a, void *v) {}
void rt_task_join(Chan **a, void *o, void (*copy)(void *, void *), Str *at) {}
void rt_spawn(Scope *s, void (*run)(Fn *), Fn *f) { (void)s; (void)run; (void)f; fflush(stdout); fputs("tasks do not run in WebAssembly yet\n", stderr); exit(101); }
#endif
// Nothing here can leave the functions that crashed, so a crash ends the program in a `catch`, too. `rt_fail` says so.
typedef struct { int64_t (*run)(void *, void *, void *); void *env, *out, *back; void (*drop_out)(void *), (*drop_back)(void *), *why; } Caught;
void rt_scope_open(void *s) { (void)s; may_wait("a scope waits for its tasks"); }
void rt_scope_group(void *s) { (void)s; }
void rt_scope_cancel(void *s) { (void)s; fflush(stdout); fputs("`scope.cancel()` does not work in the browser yet\n", stderr); exit(101); }
void rt_cancels(void) {}
void rt_box_start(void) { fflush(stdout); fputs("`Ffi.Sandbox` does not work in the browser yet\n", stderr); exit(101); }
void rt_eval_start(void) { fflush(stdout); fputs("`eval` does not work in the browser yet\n", stderr); exit(101); }
// A page has no signals.
void rt_stoppable(void) {}
void rt_serving(int64_t id, int64_t finish) { (void)id; (void)finish; }
void rt_served(int64_t id) { (void)id; }
int64_t rt_net_task(int64_t id) { (void)id; return 0; }
int64_t rt_net_again(void) { return 0; }
int64_t rt_catch(Caught *x) { catches++; int64_t code = x->run(x->env, x->out, x->back); catches--; return code; }
void rt_crash_print(Str *at, Str *msg) { fflush(stdout); fprintf(stderr, "%.*s: panic: %.*s\n", (int)at->n, at->p, (int)msg->n, msg->p); }
// The host gives a program nothing else than the functions in wasm.h, so there is nothing to lock.
void rt_lock(const char *rules) { (void)rules; }

#ifndef ALONE
extern int water_main(void);
__attribute__((export_name("main"))) int32_t start(void) { int r = water_main(); fflush(stdout); return r; }
#endif
