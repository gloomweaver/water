// The C side of art.h, and the runtime. The program waits inside of `next`, which Binaryen's `asyncify` makes possible.
#include "../wasm/wasm.c"
HOST(next) int32_t host_next(void);
HOST(number) double host_number(int32_t i);
HOST(show) void host_show(addr p, int32_t w, int32_t h);
HOST(gpu) int32_t host_gpu(void);
HOST(load) int32_t host_load(addr p, int32_t n);
HOST(table) void host_table(int32_t which, addr p, int32_t w, int32_t n);
HOST(draw) void host_draw(addr p, int32_t n, double t);
static struct { uint32_t at, end; char room[1 << 15]; } waiting __attribute__((aligned(16)));
__attribute__((export_name("waiting"))) uint32_t waiting_at(void) { waiting.at = ADDR(waiting.room); waiting.end = ADDR(waiting.room + sizeof waiting.room); return ADDR(&waiting); }
int art_next(void) { return host_next(); }
double art_number(int i) { return host_number(i); }
void art_show(const unsigned int *p, int w, int h) { host_show(ADDR(p), w, h); }
int art_gpu(void) { return host_gpu(); }
int art_load(const unsigned char *p, int n) { return host_load(ADDR(p), n); }
void art_table(int which, const float *p, int w, int n) { host_table(which, ADDR(p), w, n); }
void art_draw(const float *p, int n, double t) { host_draw(ADDR(p), n, t); }
