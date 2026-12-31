// SPDX-License-Identifier: MIT-0

// The side of `eval` that is in every program with a call of it. It starts one process before the lockdown, which starts workers when
// they are needed. Everything that a worker says is read as if an attacker wrote it.
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

typedef struct { char *p; int64_t n; char *own; } Str;
void rt_str_copy(Str *o, Str *a);
void rt_str_out(Str *o, Str *a);
void water_eval_main(int control);

enum { DONE, INVALID, OUT_OF_FUEL, OUT_OF_MEMORY, TIMED_OUT, CRASHED, NO_SANDBOX };
typedef struct { int32_t state, line; int64_t n; } Answer;
enum { MOST = 256 };
static int control = -1, idle[MOST], idles, started;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t freed = PTHREAD_COND_INITIALIZER;
static __thread int64_t state, line;
int64_t rt_eval_state(void) { return state; }
int64_t rt_eval_line(void) { return line; }

static void pair(int s[2]) {
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) { s[0] = s[1] = -1; return; }
  for (int i = 0; i < 2; i++) {
    fcntl(s[i], F_SETFD, FD_CLOEXEC);
#ifdef SO_NOSIGPIPE
    setsockopt(s[i], SOL_SOCKET, SO_NOSIGPIPE, &(int){1}, sizeof(int));
#endif
  }
}
#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif
void rt_eval_start(void) {
  if (control >= 0) return;  // a later input of a session
  int s[2]; pair(s); if (s[0] < 0) return;
  pid_t p = fork();
  if (p < 0) { close(s[0]); close(s[1]); return; }
  if (!p) {
    // Its parent ends at once, so that this program never sees it among its own children.
    pid_t q = fork(); if (q) _exit(q < 0);
    close(s[0]); water_eval_main(s[1]); _exit(0);
  }
  while (waitpid(p, 0, 0) < 0 && errno == EINTR) {}
  close(s[1]); control = s[0];
}
static int new_worker(void) {
  if (control < 0) return -1;
  int s[2]; pair(s); if (s[0] < 0) return -1;
  char byte = 0, room[CMSG_SPACE(sizeof(int))] = {0};
  struct iovec v = {&byte, 1}; struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = room, .msg_controllen = sizeof room};
  struct cmsghdr *c = CMSG_FIRSTHDR(&m); c->cmsg_level = SOL_SOCKET; c->cmsg_type = SCM_RIGHTS; c->cmsg_len = CMSG_LEN(sizeof(int));
  memcpy(CMSG_DATA(c), &s[1], sizeof(int));
  ssize_t k; while ((k = sendmsg(control, &m, MSG_NOSIGNAL)) < 0 && errno == EINTR) {}
  // macOS can close a socket that is still on its way if nobody else has it open. So this one stays open until the other side
  // says that it has it.
  if (k == 1) {
    struct pollfd p = {s[0], POLLIN, 0}; int r; while ((r = poll(&p, 1, 10000)) < 0 && errno == EINTR) {}
    k = r == 1 && recv(s[0], &byte, 1, 0) == 1;
  }
  close(s[1]);
  if (k == 1) return s[0];
  close(s[0]); return -1;
}
// Waits for a worker that is not busy, or starts one if there are fewer than cores.
static int take_worker(void) {
  long cores = sysconf(_SC_NPROCESSORS_ONLN); if (cores < 1) cores = 1; if (cores > MOST) cores = MOST;
  pthread_mutex_lock(&lock);
  while (!idles && started >= cores) pthread_cond_wait(&freed, &lock);
  int w = -1;
  if (idles) w = idle[--idles]; else started++;
  pthread_mutex_unlock(&lock);
  return w >= 0 ? w : new_worker();
}
static void give_worker(int w, int fine) {
  if (!fine && w >= 0) close(w);
  pthread_mutex_lock(&lock);
  if (fine) idle[idles++] = w; else started--;
  pthread_cond_signal(&freed);
  pthread_mutex_unlock(&lock);
}
static int64_t now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ll + t.tv_nsec; }
// Sends or receives all of it before `end`. 1 for success, 0 when the time is over, -1 when the other side is gone.
static int move(int fd, char *b, int64_t n, int64_t end, int out) {
  while (n > 0) {
    ssize_t k = out ? send(fd, b, n, MSG_NOSIGNAL | MSG_DONTWAIT) : recv(fd, b, n, MSG_DONTWAIT);
    if (k > 0) { b += k; n -= k; continue; }
    if (!k || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) return -1;
    int64_t left = end - now(); if (left <= 0) return 0;
    struct pollfd p = {fd, out ? POLLOUT : POLLIN, 0}; int64_t ms = left / 1000000 + 1;
    poll(&p, 1, ms > 1000000000 ? 1000000000 : ms);
  }
  return 1;
}
static void say(Str *o, int64_t s, const char *text) { state = s; line = 0; Str t = {(char *)text, (int64_t)strlen(text), 0}; rt_str_copy(o, &t); }
void rt_eval_run(Str *o, Str *job) {
  // The job ends with its three limits.
  int64_t limits[3] = {0}; if (job->n >= 24) memcpy(limits, job->p + job->n - 24, 24);
  int64_t max = limits[0], timeout = limits[2];
  if (timeout < 1) { say(o, TIMED_OUT, ""); return; }
  if (max < 1) { say(o, OUT_OF_MEMORY, ""); return; }
  if (limits[1] < 1) { say(o, OUT_OF_FUEL, ""); return; }
  if (max > 1ll << 40) max = 1ll << 40;
  if (timeout > 1ll << 60) timeout = 1ll << 60;
  int w = take_worker();
  if (w < 0) { give_worker(w, 0); say(o, NO_SANDBOX, ""); return; }
  // The worker keeps the time itself, for compiling and for running. This is for one that does not answer at all.
  int64_t end = now() + 2 * timeout + 2000000000ll; if (end < 0) end = INT64_MAX;
  int64_t head[2] = {job->n, timeout}; Answer a; char *b = 0;
  int ok = move(w, (char *)head, sizeof head, end, 1); if (ok == 1) ok = move(w, job->p, job->n, end, 1);
  // A worker that refuses a job early still answers.
  if (ok) ok = move(w, (char *)&a, sizeof a, end, 0);
  if (ok == 1 && (a.state < 0 || a.state > NO_SANDBOX || a.n < 0 || a.n > (max > 1 << 16 ? max : 1 << 16))) ok = -1;
  if (ok == 1) { b = malloc(a.n + 1); if (!b) ok = -1; }
  if (ok == 1) ok = move(w, b, a.n, end, 0);
  give_worker(w, ok == 1 && a.state != TIMED_OUT && a.state != NO_SANDBOX);
  if (ok == 1) { Str t = {b, a.n, 0}; rt_str_out(o, &t); state = a.state; line = a.line; }
  else say(o, ok ? CRASHED : TIMED_OUT, ok ? "the worker stopped, maybe because the code is nested too deeply" : "");
  free(b);
}
