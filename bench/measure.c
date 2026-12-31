// measure PROGRAM ARGS...: runs a program without its output, and prints its seconds and its largest resident memory in KiB
// to stderr. A process keeps the memory record of the one that started it, so this has to be a small program of its own.
#include <fcntl.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
int main(int argc, char **argv) {
  struct timespec a, b; struct rusage u; int s;
  if (argc < 2) return 2;
  clock_gettime(CLOCK_MONOTONIC, &a);
  pid_t p = fork();
  if (!p) { dup2(open("/dev/null", O_WRONLY), 1); execvp(argv[1], argv + 1); _exit(127); }
  if (p < 0 || wait4(p, &s, 0, &u) != p || s) return 1;
  clock_gettime(CLOCK_MONOTONIC, &b);
#ifdef __APPLE__
  u.ru_maxrss /= 1024;
#endif
  fprintf(stderr, "%.6f %ld\n", (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) / 1e9, u.ru_maxrss);
  return 0;
}
