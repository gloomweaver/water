// The C side of art.h, and the runtime. The program waits inside of `next`, which Binaryen's `asyncify` makes possible.
#include "../wasm/wasm.c"
HOST(next) int32_t host_next(void);
HOST(number) double host_number(int32_t i);
HOST(show) void host_show(addr p, int32_t w, int32_t h);
static struct { uint32_t at, end; char room[1 << 15]; } waiting __attribute__((aligned(16)));
__attribute__((export_name("waiting"))) uint32_t waiting_at(void) { waiting.at = ADDR(waiting.room); waiting.end = ADDR(waiting.room + sizeof waiting.room); return ADDR(&waiting); }
int art_next(void) { return host_next(); }
double art_number(int i) { return host_number(i); }
void art_show(const unsigned int *p, int w, int h) { host_show(ADDR(p), w, h); }
