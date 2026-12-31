/* C code for tests/run/ccalls.water: structs by value and callbacks. */
#ifndef CALLS_H
#define CALLS_H
#include <stdlib.h>

typedef struct { int x, y; } point;
typedef struct { double a, b; } vec;
typedef struct { double a, b, c; } vec3;
struct mixed { signed char k; float f; point p; };
typedef struct { long id; point at; unsigned char flag; double w; } wide;
typedef struct { unsigned char b; } tiny;
struct call_int { unsigned short a; _Bool b; };
struct call_int call_int(struct call_int s);

point pt_swap(point p);
vec3 vec3_scale(vec3 v, double k);
vec vec_scale(vec v, double k);
struct mixed mix(struct mixed m, point p);
wide widen(wide w, long n);
tiny tiny_next(tiny t);
double spill(int a, int b, int c, int d, int e, int f, int g, point p, wide w, vec v, vec v2, vec v3, signed char last);
long sum_points(const point *p, int n);
void move_points(point *p, int n);

typedef int (*visit)(int, void *);
int each(int n, visit f, void *data);
point map_point(point p, point (*f)(point));
double map_vec(vec v, vec (*f)(vec, wide), wide w);
long narrow(signed char (*f)(signed char, unsigned char, short, unsigned short, unsigned, float, _Bool));
void nothing(void (*f)(void));
void keep(void (*f)(void));
void call_kept(void);
void on_thread(void (*f)(void));
int rows(int (*f)(void *, int, char **));

typedef struct { int n[3]; } arr;
typedef struct { unsigned bit : 3; } bits;
typedef union { int i; float f; } either;
#pragma pack(push, 1)
typedef struct { char a; int b; } packed;
#pragma pack(pop)
arr odd_arr(void);
bits odd_bits(void);
either odd_union(void);
packed odd_packed(void);
struct hidden odd_hidden(void);
void odd_callback(void (*f)(long double));
// What the system allows C code to do. 1 is yes.
int try_read(const char *path);
int try_write(const char *path);
int try_empty(const char *path);
int try_start(void);
int try_connect(int port);
int try_listen(int port);
int try_netlink(void);
int try_signal(void);
int try_thread(void);
// For texts that are not copied
void *view(int n);
int sum_bytes(const unsigned char *p, int n);
int same_place(const void *a, const void *b);
int spy(void);
#endif
