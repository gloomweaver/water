#include "calls.h"
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <signal.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
struct call_int call_int(struct call_int s) { s.a++; s.b = !s.b; return s; }
point pt_swap(point p) { return (point){p.y, p.x}; }
vec3 vec3_scale(vec3 v, double k) { return (vec3){v.a * k, v.b * k, v.c * k}; }
vec vec_scale(vec v, double k) { return (vec){v.a * k, v.b * k}; }
struct mixed mix(struct mixed m, point p) { m.k--; m.f *= 2; m.p.x += p.x; m.p.y += p.y; return m; }
wide widen(wide w, long n) { w.id += n; w.at.x++; w.flag ^= 255; w.w /= 2; return w; }
tiny tiny_next(tiny t) { t.b++; return t; }
double spill(int a, int b, int c, int d, int e, int f, int g, point p, wide w, vec v, vec v2, vec v3, signed char last) {
  return a + b + c + d + e + f + g + p.x * 100 + p.y * 1000 + w.id + w.at.y + w.flag + w.w + v.a + v2.b * 10 + v3.b * 100 + last * 1e6;
}
long sum_points(const point *p, int n) { long s = 0; for (int i = 0; i < n; i++) s += p[i].x * 10 + p[i].y; return s; }
void move_points(point *p, int n) { for (int i = 0; i < n; i++) p[i].x += 100; }
int each(int n, visit f, void *data) { for (int i = 0; i < n; i++) { int r = f(i, data); if (r) return r; } return 0; }
point map_point(point p, point (*f)(point)) { return f(f(p)); }
double map_vec(vec v, vec (*f)(vec, wide), wide w) { v = f(v, w); return v.a + v.b; }
long narrow(signed char (*f)(signed char, unsigned char, short, unsigned short, unsigned, float, _Bool)) { return f(-5, 250, -30000, 60000, 4000000000u, 0.5f, 1); }
void nothing(void (*f)(void)) { f(); }
static void (*kept)(void);
void keep(void (*f)(void)) { kept = f; }
void call_kept(void) { kept(); }
static void *run(void *f) { ((void (*)(void))f)(); return 0; }
void on_thread(void (*f)(void)) { pthread_t t; pthread_create(&t, 0, run, (void *)f); pthread_join(t, 0); }
int rows(int (*f)(void *, int, char **)) { char *r[] = {"id", "title", 0}; return f(0, 2, r); }
static int opens(const char *path, int how) { int fd = open(path, how); if (fd >= 0) close(fd); return fd >= 0; }
int try_read(const char *path) { return opens(path, O_RDONLY); }
// How many ways to empty a file without the right to write to it work. The last two ask for no such right, or for none at all.
int try_empty(const char *path) {
  int ok = !truncate(path, 0), how[] = {O_RDONLY | O_TRUNC, O_ACCMODE | O_TRUNC};
  for (int i = 0; i < 2; i++) { int fd = open(path, how[i]); if (fd >= 0) { ok++; close(fd); } }
  return ok;
}
int try_write(const char *path) { return opens(path, O_WRONLY); }
int try_start(void) {
  pid_t p = fork(); int st = 0;
  if (p == 0) { char *a[] = {"/usr/bin/true", 0}; execv(a[0], a); _exit(1); }
  return p > 0 && waitpid(p, &st, 0) == p && st == 0;
}
static int try_port(int port, int own) {
  int s = socket(AF_INET, SOCK_STREAM, 0); if (s < 0) return 0;
  struct sockaddr_in a; memset(&a, 0, sizeof a); a.sin_family = AF_INET; a.sin_port = htons(port); a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
  int e = (own ? bind : connect)(s, (struct sockaddr *)&a, sizeof a) ? errno : 0; close(s);
  // Nobody listens there, so being refused by the other side is the best that can happen.
  return e == 0 || e == ECONNREFUSED || e == EADDRINUSE;
}
int try_connect(int port) { return try_port(port, 0); }
int try_listen(int port) { return try_port(port, 1); }
// The network's configuration of this computer, which only Linux tells through a socket
int try_netlink(void) {
#ifdef __linux__
  int f = socket(AF_NETLINK, SOCK_RAW, 0); if (f < 0) return 0;
  close(f); return 1;
#else
  return 0;
#endif
}
int try_signal(void) { return kill(getppid(), 0) == 0; }
static void *same(void *x) { return x; }
int try_thread(void) { pthread_t t; return pthread_create(&t, 0, same, 0) == 0 && pthread_join(t, 0) == 0; }
int sum_bytes(const unsigned char *p, int n) { int all = 0; for (int i = 0; i < n; i++) all += p[i]; return all; }
int same_place(const void *a, const void *b) { return a == b; }
void *view(int n) { return n == 3 ? 0 : &errno; }
// How many ways this process has to learn something about others
#ifdef __APPLE__
#include <libproc.h>
#include <sys/sysctl.h>
int spy(void) {
  static char b[1 << 20]; int other = getppid(), args[3] = {CTL_KERN, KERN_PROCARGS2, other}, all[3] = {CTL_KERN, KERN_PROC, KERN_PROC_ALL};
  size_t n = sizeof b, m = sizeof b, k = sizeof b;
  return !sysctl(args, 3, b, &n, 0, 0) + !sysctl(all, 3, b, &m, 0, 0) + !sysctlbyname("kern.hostname", b, &k, 0, 0) + (proc_listpids(1, 0, b, 4096) > 0) + (proc_pidpath(other, b, 4096) > 0) + !kill(other, 0);
}
#else
int spy(void) { return (open("/proc/1/cmdline", O_RDONLY) >= 0) + (open("/proc/self/environ", O_RDONLY) >= 0) + !kill(1, 0) + !kill(getpid(), 0) + (getppid() > 0); }
#endif
