#include "calls.h"
#include <pthread.h>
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
