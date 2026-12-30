#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
// A list that grows, as in the Water program, but without checks of the index.
static int64_t count(int64_t n) {
  bool *prime = 0; int64_t len = 0, cap = 0;
  for (int64_t i = 0; i < n; i++) {
    if (len == cap) { cap = cap ? cap * 2 : 4; prime = realloc(prime, cap); if (!prime) exit(1); }
    prime[len++] = true;
  }
  int64_t found = 0;
  for (int64_t i = 2; i < n; i++)
    if (prime[i]) { found++; for (int64_t k = i * i; k < n; k += i) prime[k] = false; }
  free(prime);
  return found;
}
int main(void) { int64_t sum = 0; for (int i = 0; i < 10; i++) sum += count(10000000); printf("%lld\n", (long long)sum); }
