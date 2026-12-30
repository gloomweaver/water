// SPDX-License-Identifier: MIT
// Tests the heap of the runtime alone: threads take, resize and free blocks, also those of others, begin and end, and look at what is in every block.
// `cc -g -fsanitize=thread tests/heap/heap.c -lpthread -lm` looks for races too.
#define _GNU_SOURCE
#define main main_of_runtime
#include "../../runtime/rt.c"
#undef main
int water_main(void) { return 0; }

enum { PLACES = 5000, THREADS = 6, ROUNDS = 6, STEPS = 50000 };
typedef uint8_t Byte;
static _Atomic(Byte *) places[PLACES]; static _Atomic int wrong;

static void check(int ok, const char *what) { if (!ok && !wrong++) fprintf(stderr, "wrong: %s\n", what); }
static uint32_t length(Byte *p) { uint32_t n; memcpy(&n, p, 4); return n; }
static void write_block(Byte *p, uint32_t n) { memcpy(p, &n, 4); for (uint32_t i = 4; i < n; i++) p[i] = (Byte)(n * 7 + i); }
static void read_block(Byte *p, uint32_t upto) {
  uint32_t n = length(p), i = 4; if (upto > n) upto = n;
  while (i < upto && p[i] == (Byte)(n * 7 + i)) i++;
  check(i >= upto, "what is in a block");
}
static uint64_t next(uint64_t *s) { *s ^= *s << 13; *s ^= *s >> 7; return *s ^= *s << 17; }
static uint32_t some_size(uint64_t *s) { uint64_t r = next(s); return 4 + (r >> 8) % (r % 32 == 0 ? 20000 : r % 4 == 0 ? 3000 : 200); }

static void *work(void *seed) {
  uint64_t s = (uintptr_t)seed * 7919 + 1;
  for (int i = 0; i < STEPS; i++) {
    uint32_t n = some_size(&s); Byte *p = heap_new(n);
    check(((uintptr_t)p & (n <= 8 ? 7 : 15)) == 0, "where a block begins"); check(size_of(p) >= n, "the size of a block");
    write_block(p, n);
    if (next(&s) % 8 == 0) { uint32_t m = some_size(&s); p = heap_grow(p, m); if (m >= 4) read_block(p, m); write_block(p, m); }
    Byte *old = atomic_exchange(&places[next(&s) % PLACES], p); if (old) { read_block(old, UINT32_MAX); heap_free(old); }
  }
  return 0;
}

#ifdef OWN_HEAP
// How many blocks are in use, once all threads have ended
static long in_use(void) {
  long n = 0;
  for (Home *m = idle_homes; m; m = m->idle) far_home(m);
  for (Slab *s = slabs; s < slabs + region_used / PAGE_; s++) if (s->size) n += s->used;
  return n;
}
// Leaves empty pages behind when it ends
static void *some_pages(void *x) { void *p[2000]; for (int i = 0; i < 2000; i++) p[i] = heap_new(1000); for (int i = 0; i < 2000; i++) heap_free(p[i]); return x; }
static long homes(void) { long n = 0; for (Home *m = idle_homes; m; m = m->idle) n++; return n; }
#endif

int main(void) {
  for (int r = 0; r < ROUNDS; r++) {
    pthread_t t[THREADS]; for (long i = 0; i < THREADS; i++) check(!pthread_create(&t[i], 0, work, (void *)(r * 100 + i)), "a new thread");
    for (int i = 0; i < THREADS; i++) { pthread_join(t[i], 0); pages_cool(); }
  }
  for (int i = 0; i < PLACES; i++) if (places[i]) { read_block(places[i], UINT32_MAX); heap_free(places[i]); }
#ifdef OWN_HEAP
  check(in_use() == 0, "blocks that nobody has are still in use"); check(homes() <= THREADS, "threads that ended left their pages behind");
  uintptr_t used = region_used;
  for (int i = 0; i < 400; i++) { pthread_t t; check(!pthread_create(&t, 0, some_pages, 0), "a new thread"); pthread_join(t, 0); }
  check(region_used - used < 32 << 20, "threads that ended took empty pages with them");
  // Sizes that change use the room of those before.
  enum { MANY = 40000 }; static void *all[MANY]; uintptr_t before = region_used;
  for (int size = 1000; size > 500; size -= 100) for (int i = 0; i < MANY; i++) { if (i % 20 == 0 && all[i]) continue; if (all[i]) heap_free(all[i]); all[i] = heap_new(size); }
  check(region_used - before < (uintptr_t)MANY * 1024 * 3 / 2, "sizes that change take too much memory");
  for (int i = 0; i < MANY; i++) heap_free(all[i]);
  check(page_count <= KEEP_ALL, "pages that the system should have back");
#endif
  puts(wrong ? "failed" : "ok"); return wrong != 0;
}
