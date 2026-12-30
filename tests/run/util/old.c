// Loaded in front of the C library, to test the lockdown as on another system. OLD is the version of Landlock that the system claims to
// have, or the call that fails: `landlock`, `rule`, `restrict`, `privs` or `seccomp`.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>

static int fails(const char *what) {
  const char *old = getenv("OLD");
  if (!old || strcmp(old, what)) return 0;
  errno = ENOSYS; return 1;
}
long syscall(long n, ...) {
  static long (*real)(long, ...); if (!real) real = dlsym(RTLD_NEXT, "syscall");
  va_list v; va_start(v, n); long a[6]; for (int i = 0; i < 6; i++) a[i] = va_arg(v, long);
  va_end(v);
  const char *old = getenv("OLD");
  if (n == 444 && a[2] == 1 && old && atoi(old)) return atoi(old);
  if (n == 444 && fails("landlock") || n == 445 && fails("rule") || n == 446 && fails("restrict")) return -1;
  return real(n, a[0], a[1], a[2], a[3], a[4], a[5]);
}
int prctl(int what, ...) {
  static int (*real)(int, ...); if (!real) real = dlsym(RTLD_NEXT, "prctl");
  va_list v; va_start(v, what); long a[4]; for (int i = 0; i < 4; i++) a[i] = va_arg(v, long);
  va_end(v);
  if (what == PR_SET_NO_NEW_PRIVS && fails("privs") || what == PR_SET_SECCOMP && fails("seccomp")) return -1;
  return real(what, a[0], a[1], a[2], a[3]);
}
