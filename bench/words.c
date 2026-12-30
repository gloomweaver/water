#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
// The same work: one block of memory for each word, and a merge sort that copies pointers only.
static void sort(char **a, char **t, int64_t n) {
  if (n < 2) return;
  int64_t m = n / 2, i = 0, j = m, k = 0;
  sort(a, t, m); sort(a + m, t, n - m);
  while (i < m || j < n) t[k++] = j == n || (i < m && strcmp(a[j], a[i]) >= 0) ? a[i++] : a[j++];
  memcpy(a, t, n * sizeof *a);
}
int main(void) {
  int64_t seed = 1, n = 1000000, distinct = 0;
  char **w = malloc(n * sizeof *w), **t = malloc(n * sizeof *t);
  for (int64_t i = 0; i < n; i++) {
    seed = (seed * 1103515245 + 12345) % 2147483648; char b[32];
    int k = snprintf(b, sizeof b, "w%lld", (long long)(seed % 100000));
    w[i] = malloc(k + 1); memcpy(w[i], b, k + 1);
  }
  sort(w, t, n);
  for (int64_t i = 0; i < n; i++) distinct += i == 0 || strcmp(w[i], w[i - 1]);
  printf("%lld %s %s\n", (long long)distinct, w[0], w[n - 1]);
  for (int64_t i = 0; i < n; i++) free(w[i]);
  free(w); free(t);
}
