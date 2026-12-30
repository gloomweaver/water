#include <stdint.h>
#include <stdio.h>
typedef struct { double x, y, z, vx, vy, vz, mass; } Body;
static double root(double x) { double r = x < 1.0 ? 1.0 : x; for (int i = 0; i < 12; i++) r = (r + x / r) * 0.5; return r; }
static void advance(Body *b, int64_t n, double dt) {
  for (int64_t i = 0; i < n; i++)
    for (int64_t j = i + 1; j < n; j++) {
      double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
      double d2 = dx * dx + dy * dy + dz * dz, mag = dt / (d2 * root(d2)), p = b[j].mass * mag, q = b[i].mass * mag;
      b[i].vx -= dx * p; b[i].vy -= dy * p; b[i].vz -= dz * p;
      b[j].vx += dx * q; b[j].vy += dy * q; b[j].vz += dz * q;
    }
  for (int64_t i = 0; i < n; i++) { b[i].x += dt * b[i].vx; b[i].y += dt * b[i].vy; b[i].z += dt * b[i].vz; }
}
int main(void) {
  Body b[5];
  for (int i = 0; i < 5; i++) { double k = i; b[i] = (Body){k * 4.0, k * k - 3.0, k * 0.5, 0.1 * k, 0.3 - 0.1 * k, 0.01 * k, 10.0 / (k + 1.0)}; }
  for (int i = 0; i < 2000000; i++) advance(b, 5, 0.001);
  printf("%lld\n", (long long)(b[0].x * 1000000.0));
}
