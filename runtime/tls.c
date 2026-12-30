// SPDX-License-Identifier: MIT-0

// Encrypted connections, for programs that can open one. The encryption is the system's own, so that programs contain nothing of it and
// get its updates: the Network framework on macOS, and OpenSSL on Linux. Both are loaded when the first connection needs them.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

typedef struct { char *p; int64_t n; char *own; } Str;
// As in rt.c
typedef struct { ssize_t (*read)(void *, char *, size_t); int (*write)(void *, const char *, size_t); void (*finish)(void *), (*stop)(void *), (*end)(void *); const char *(*peer)(void *); } Tls;
int64_t rt_net_add(int fd, const Tls *how, void *tls);
void rt_net_failed(int e, const char *msg);
int64_t rt_clock_mono(void);
enum { UNTRUSTED = -1 };  // in place of an error number

static __thread char text[300];
static int failed(int e, const char *before, const char *msg) { snprintf(text, sizeof text, "%s%s", before, msg); rt_net_failed(e, text); return -1; }

#ifdef __linux__
#include <dlfcn.h>
#include <poll.h>
int rt_net_dial(Str *host, int64_t port, int64_t ns);

// Only what is needed of OpenSSL's headers, which most systems do not have. All of it is the same in versions 3 and 4.
#define FUNCTIONS(F) \
  F(const void *, TLS_client_method, (void)) \
  F(void *, SSL_CTX_new, (const void *)) \
  F(long, SSL_CTX_ctrl, (void *, int, long, void *)) \
  F(int, SSL_CTX_set_default_verify_paths, (void *)) \
  F(void, SSL_CTX_set_verify, (void *, int, void *)) \
  F(void *, SSL_new, (void *)) \
  F(void, SSL_free, (void *)) \
  F(long, SSL_ctrl, (void *, int, long, void *)) \
  F(void *, SSL_get0_param, (void *)) \
  F(int, SSL_set1_host, (void *, const char *)) \
  F(void, SSL_set_bio, (void *, void *, void *)) \
  F(int, SSL_connect, (void *)) \
  F(int, SSL_read, (void *, void *, int)) \
  F(int, SSL_write, (void *, const void *, int)) \
  F(int, SSL_shutdown, (void *)) \
  F(int, SSL_get_error, (const void *, int)) \
  F(long, SSL_get_verify_result, (const void *)) \
  F(int, X509_VERIFY_PARAM_set1_ip_asc, (void *, const char *)) \
  F(const char *, X509_verify_cert_error_string, (long)) \
  F(void *, BIO_meth_new, (int, const char *)) \
  F(int, BIO_meth_set_read, (void *, int (*)(void *, char *, int))) \
  F(int, BIO_meth_set_write, (void *, int (*)(void *, const char *, int))) \
  F(int, BIO_meth_set_ctrl, (void *, long (*)(void *, int, long, void *))) \
  F(void *, BIO_new, (const void *)) \
  F(void, BIO_set_data, (void *, void *)) \
  F(void *, BIO_get_data, (void *)) \
  F(void, BIO_set_init, (void *, int)) \
  F(void, BIO_set_flags, (void *, int)) \
  F(void, BIO_clear_flags, (void *, int)) \
  F(void, ERR_clear_error, (void)) \
  F(unsigned long, ERR_get_error, (void)) \
  F(const char *, ERR_reason_error_string, (unsigned long))
#define F(type, name, args) static type (*name) args;
FUNCTIONS(F)
#undef F

enum { VERIFY_PEER = 1, WANT_READ = 2, WANT_WRITE = 3, BY_SYSTEM = 5, NO_MORE = 6, RETRY = 8, FOR_READING = 1, FOR_WRITING = 2, CTRL_EOF = 2, CTRL_FLUSH = 11 };
static void *settings, *pipe_; static const char *missing = "encrypted connections need OpenSSL 3 or 4 (libssl), which is not installed";

// `ssl` may be used by one task at a time, so nobody waits for the other side while they hold `lock`. `writing` keeps texts apart.
typedef struct { void *ssl; int fd, error, eof, broken; int64_t ns; _Atomic int stopped; pthread_mutex_t lock, writing; } Link;

static int moved(void *bio, ssize_t n, int why) {
  Link *l = BIO_get_data(bio);
  BIO_clear_flags(bio, FOR_READING | FOR_WRITING | 4 | RETRY);
  if (n < 0) { if (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR) BIO_set_flags(bio, why | RETRY); else l->error = errno; }
  else if (!n && why == FOR_READING) l->eof = 1;
  return (int)n;
}
static int get(void *bio, char *p, int n) { return moved(bio, recv(((Link *)BIO_get_data(bio))->fd, p, n, MSG_DONTWAIT), FOR_READING); }
static int put(void *bio, const char *p, int n) { return moved(bio, send(((Link *)BIO_get_data(bio))->fd, p, n, MSG_DONTWAIT | MSG_NOSIGNAL), FOR_WRITING); }
static long control(void *bio, int what, long n, void *p) { (void)n; (void)p; return what == CTRL_FLUSH || (what == CTRL_EOF && ((Link *)BIO_get_data(bio))->eof); }

static void prepare(void) {
  static const char *const names[] = {"libssl.so.3", "libssl.so.4", 0}; void *lib = 0;
  for (int i = 0; names[i] && !lib; i++) lib = dlopen(names[i], RTLD_NOW | RTLD_LOCAL);
  if (!lib) return;
#define F(type, name, args) if (!(*(void **)&name = dlsym(lib, #name))) return;
  FUNCTIONS(F)
#undef F
  missing = "OpenSSL does not start";
  void *how = BIO_meth_new(0x80 | 0x400, "water"), *s = SSL_CTX_new(TLS_client_method());
  if (!how || !s) return;
  BIO_meth_set_read(how, get); BIO_meth_set_write(how, put); BIO_meth_set_ctrl(how, control);
  SSL_CTX_ctrl(s, 123, 0x0303, 0);  // at least TLS 1.2
  SSL_CTX_ctrl(s, 33, 1 | 2 | 4, 0);  // may write a part, from memory that moved, and reads go on after messages of the protocol
  SSL_CTX_set_verify(s, VERIFY_PEER, 0);
  // The system's certificates, or those that SSL_CERT_FILE and SSL_CERT_DIR name
  SSL_CTX_set_default_verify_paths(s);
  ERR_clear_error();
  pipe_ = how; settings = s;
}

// Waits until the socket is ready. With an `end` of 0, forever.
static int ready(Link *l, int why, int64_t end) {
  struct pollfd p = {l->fd, why == WANT_READ ? POLLIN : POLLOUT, 0};
  for (;;) {
    int64_t left = (end - rt_clock_mono() + 999999) / 1000000;
    int n = poll(&p, 1, !end ? -1 : left < 0 ? 0 : left > 1000000000 ? 1000000000 : (int)left);
    if (n > 0) return 1;
    if (!n && left > 1000000000) continue;
    if (!n) return failed(ETIMEDOUT, "", "timed out");
    if (errno != EINTR) return failed(errno, "", strerror(errno));
  }
}
enum { CONNECT, READ, WRITE };
// One step of the protocol, again until it is done: how many bytes, 0 at the end of what the other side sends, or -1.
static ssize_t step(Link *l, int what, void *p, size_t n, int64_t end) {
  if (n > 1 << 30) n = 1 << 30;
  for (;;) {
    pthread_mutex_lock(&l->lock);
    ERR_clear_error(); l->error = 0;
    int r = what == CONNECT ? SSL_connect(l->ssl) : what == READ ? SSL_read(l->ssl, p, (int)n) : SSL_write(l->ssl, p, (int)n);
    int why = r > 0 ? 0 : SSL_get_error(l->ssl, r), error = l->error, eof = l->eof; long trust = SSL_get_verify_result(l->ssl);
    if (why && why != WANT_READ && why != WANT_WRITE && why != NO_MORE) l->broken = 1;
    unsigned long first = ERR_get_error();
    pthread_mutex_unlock(&l->lock);
    if (r > 0) return r;
    if (l->stopped) return what == READ ? 0 : failed(EBADF, "", "the connection is closed");
    if (why == NO_MORE) return what == READ ? 0 : failed(EPIPE, "", "the other side has closed the connection");
    if (why == WANT_READ || why == WANT_WRITE) { if (ready(l, why, end) < 0) return -1; continue; }
    if (what == CONNECT && trust) return failed(UNTRUSTED, "the certificate cannot be trusted: ", X509_verify_cert_error_string(trust));
    if (error) return failed(error, "", strerror(error));
    if (eof) return failed(ECONNRESET, "", "the connection was cut off");
    const char *reason = first ? ERR_reason_error_string(first) : 0;
    return failed(EPROTO, "TLS: ", reason ? reason : "the other side does not follow the protocol");
  }
}
static int64_t until(Link *l) { return l->ns > 0 ? rt_clock_mono() + l->ns : 0; }
static ssize_t tls_read(void *t, char *p, size_t n) { return step(t, READ, p, n, until(t)); }
static int tls_write(void *t, const char *p, size_t n) {
  Link *l = t; ssize_t k = 0;
  pthread_mutex_lock(&l->writing);
  while (n > 0 && (k = step(l, WRITE, (void *)p, n, until(l))) > 0) { p += k; n -= k; }
  pthread_mutex_unlock(&l->writing);
  return k < 0 ? -1 : 0;
}
// Says that nothing more comes, so that the other side knows that nobody cut the text off.
static void tls_finish(void *t) {
  Link *l = t; pthread_mutex_lock(&l->writing); pthread_mutex_lock(&l->lock);
  if (!l->broken) { SSL_shutdown(l->ssl); ERR_clear_error(); }
  pthread_mutex_unlock(&l->lock); pthread_mutex_unlock(&l->writing);
}
static void tls_stop(void *t) { ((Link *)t)->stopped = 1; }
static void release(Link *l) { SSL_free(l->ssl); pthread_mutex_destroy(&l->lock); pthread_mutex_destroy(&l->writing); free(l); }
static void tls_end(void *t) { tls_finish(t); release(t); }
static const Tls how = {tls_read, tls_write, tls_finish, tls_stop, tls_end, 0};

int64_t rt_tls_connect(Str *host, int64_t port, int64_t ns) {
  static pthread_once_t once = PTHREAD_ONCE_INIT; pthread_once(&once, prepare);
  if (!settings) { rt_net_failed(ENOSYS, missing); return 0; }
  int64_t end = ns > 0 ? rt_clock_mono() + ns : 0; int fd = rt_net_dial(host, port, ns);
  if (fd < 0) return 0;
  Link *l = calloc(1, sizeof *l); char *name = strndup(host->p, host->n); void *bio = BIO_new(pipe_), *ssl = SSL_new(settings);
  if (!l || !name || !bio || !ssl) { fputs("out of memory\n", stderr); exit(1); }
  pthread_mutex_init(&l->lock, 0); pthread_mutex_init(&l->writing, 0);
  l->fd = fd; l->ssl = ssl; l->ns = ns;
  BIO_set_data(bio, l); BIO_set_init(bio, 1); SSL_set_bio(ssl, bio, bio);
  // Certificates have names without the dot that may end a full name.
  size_t n = strlen(name); if (n > 1 && name[n - 1] == '.') name[n - 1] = 0;
  int named = X509_VERIFY_PARAM_set1_ip_asc(SSL_get0_param(ssl), name);
  if (!named) named = SSL_set1_host(ssl, name) && SSL_ctrl(ssl, 55, 0, name);  // which name to check, and which to ask for
  free(name);
  if (named ? step(l, CONNECT, 0, 0, end) > 0 : (failed(EINVAL, "", "a certificate cannot have this name"), 0)) return rt_net_add(fd, &how, l);
  release(l); close(fd); return 0;
}
#else
#include <Network/Network.h>
#include <Security/Security.h>
#include <dlfcn.h>

// These frameworks are loaded with the first connection, too, because they would make every start of a program 1 ms slower.
#define FUNCTIONS(F) \
  F(CFDataAppendBytes) F(CFDataCreateMutable) F(CFErrorCopyDescription) F(CFRelease) F(CFStringCreateWithCString) F(CFStringGetCString) \
  F(SecCopyErrorMessageString) F(SecItemImport) F(SecPolicyCreateSSL) F(SecTrustEvaluateWithError) F(SecTrustSetAnchorCertificates) \
  F(SecTrustSetAnchorCertificatesOnly) F(SecTrustSetPolicies) F(nw_connection_cancel) F(nw_connection_copy_current_path) \
  F(nw_connection_create) F(nw_connection_receive) F(nw_connection_send) F(nw_connection_set_queue) \
  F(nw_connection_set_state_changed_handler) F(nw_connection_start) F(nw_endpoint_copy_address_string) F(nw_endpoint_copy_port_string) \
  F(nw_endpoint_create_host) F(nw_endpoint_get_type) F(nw_error_get_error_code) F(nw_error_get_error_domain) \
  F(nw_parameters_create_secure_tcp) F(nw_parameters_set_prefer_no_proxy) F(nw_path_copy_effective_remote_endpoint) F(nw_release) \
  F(nw_tcp_options_set_no_delay) F(nw_tls_copy_sec_protocol_options) F(sec_protocol_options_set_min_tls_protocol_version) \
  F(sec_protocol_options_set_verify_block) F(sec_release) F(sec_trust_copy_ref)
#define F(name) __typeof__(name) *name;
static struct { FUNCTIONS(F) } apple;
#undef F
static nw_content_context_t ordinary, last; static int loaded;
static void prepare(void) {
  static const char *const paths[] = {"Network", "Security", "CoreFoundation"}; void *libs[3];
  for (int i = 0; i < 3; i++) {
    char path[100]; snprintf(path, sizeof path, "/System/Library/Frameworks/%s.framework/%s", paths[i], paths[i]);
    if (!(libs[i] = dlopen(path, RTLD_NOW | RTLD_LOCAL))) return;
  }
#define F(name) for (int i = 0; i < 3 && !apple.name; i++) apple.name = (__typeof__(name) *)dlsym(libs[i], #name); \
  if (!apple.name) return;
  FUNCTIONS(F)
#undef F
  nw_content_context_t *o = dlsym(libs[0], "_nw_content_context_default_message"), *l = dlsym(libs[0], "_nw_content_context_final_send");
  if (!o || !l) return;
  ordinary = *o; last = *l; loaded = 1;
}

// The framework calls back on a queue of its own. A task waits for `news` until what it needs is there.
typedef struct {
  nw_connection_t line; dispatch_queue_t queue; pthread_mutex_t lock; pthread_cond_t news; int64_t ns;
  _Atomic int uses; int open, gone, stopped, asked, ended;
  int error; char why[300], refused[300], peer[150], *name;
  // What came and nobody has read yet
  dispatch_data_t came;
  CFArrayRef roots;
} Link;
static Link *keep(Link *l) { l->uses++; return l; }
static void leave(Link *l) {
  if (--l->uses) return;
  if (l->came) dispatch_release(l->came);
  if (l->roots) apple.CFRelease(l->roots);
  apple.nw_release(l->line); dispatch_release(l->queue); pthread_mutex_destroy(&l->lock); pthread_cond_destroy(&l->news); free(l->name); free(l);
}
// The caller holds the lock. The first error is the one that counts.
static void went_wrong(Link *l, nw_error_t e) {
  if (l->error || !e) return;
  int code = apple.nw_error_get_error_code(e); nw_error_domain_t from = apple.nw_error_get_error_domain(e);
  if (*l->refused) { l->error = UNTRUSTED; snprintf(l->why, sizeof l->why, "the certificate cannot be trusted: %s", l->refused); return; }
  if (from == nw_error_domain_posix) { l->error = code; snprintf(l->why, sizeof l->why, "%s", strerror(code)); return; }
  if (from == nw_error_domain_dns) { l->error = code == -65554 || code == -65538 ? ENOENT : EIO; snprintf(l->why, sizeof l->why, code == -65554 || code == -65538 ? "no such host" : "the name service failed (%d)", code); return; }
  char said[200] = ""; CFStringRef s = apple.SecCopyErrorMessageString(code, 0);
  if (s) { apple.CFStringGetCString(s, said, sizeof said, kCFStringEncodingUTF8); apple.CFRelease(s); }
  switch (code) {
    case errSSLXCertChainInvalid: case errSSLBadCert: case errSSLUnknownRootCert: case errSSLNoRootCert: case errSSLCertExpired: case errSSLCertNotYetValid: case errSSLHostNameMismatch:
      l->error = UNTRUSTED; snprintf(l->why, sizeof l->why, "the certificate cannot be trusted: %s", said); break;
    default: l->error = EPROTO; snprintf(l->why, sizeof l->why, "TLS: %s (%d)", *said ? said : "the other side does not follow the protocol", code);
  }
}
// Waits for the next call from the framework. The caller holds the lock. 0 when the time is up.
static int wait_until(Link *l, int64_t end) {
  if (!end) { pthread_cond_wait(&l->news, &l->lock); return 1; }
  int64_t left = end - rt_clock_mono(); if (left <= 0) return 0;
  struct timespec t = {left / 1000000000, left % 1000000000};
  pthread_cond_timedwait_relative_np(&l->news, &l->lock, &t); return 1;
}
static int64_t until(Link *l) { return l->ns > 0 ? rt_clock_mono() + l->ns : 0; }
static int say(Link *l) { snprintf(text, sizeof text, "%s", l->why); rt_net_failed(l->error, text); return -1; }

static void ask(Link *l) {
  l->asked = 1; keep(l);
  apple.nw_connection_receive(l->line, 1, 65536, ^(dispatch_data_t data, nw_content_context_t about, bool complete, nw_error_t e) {
    (void)about;
    pthread_mutex_lock(&l->lock);
    l->asked = 0;
    if (data) { dispatch_retain(data); l->came = data; }
    if (complete && !e) l->ended = 1;
    went_wrong(l, e);
    pthread_cond_broadcast(&l->news); pthread_mutex_unlock(&l->lock);
    leave(l);
  });
}
static ssize_t tls_read(void *t, char *p, size_t n) {
  Link *l = t; int64_t end = until(l); ssize_t r = -2;
  pthread_mutex_lock(&l->lock);
  while (r == -2) {
    if (l->stopped) r = 0;
    else if (l->came) {
      size_t have = dispatch_data_get_size(l->came), k = have < n ? have : n; __block size_t at = 0;
      dispatch_data_apply(l->came, ^bool(dispatch_data_t part, size_t from, const void *b, size_t size) {
        (void)part; (void)from; if (size > k - at) size = k - at;
        memcpy(p + at, b, size); at += size; return at < k;
      });
      dispatch_data_t rest = k < have ? dispatch_data_create_subrange(l->came, k, have - k) : 0;
      dispatch_release(l->came); l->came = rest; r = k;
    }
    else if (l->ended) r = 0;
    else if (l->error) r = say(l);
    else { if (!l->asked) ask(l); if (!wait_until(l, end)) r = failed(ETIMEDOUT, "", "timed out"); }
  }
  pthread_mutex_unlock(&l->lock); return r;
}
static int tls_write(void *t, const char *p, size_t n) {
  Link *l = t; int r = 0;
  while (n > 0 && !r) {
    size_t k = n < 1 << 18 ? n : 1 << 18; _Atomic int *done = calloc(1, sizeof *done); if (!done) { fputs("out of memory\n", stderr); exit(1); }
    *done = 2;  // this function and the block
    dispatch_data_t data = dispatch_data_create(p, k, l->queue, DISPATCH_DATA_DESTRUCTOR_DEFAULT); int64_t end = until(l);
    pthread_mutex_lock(&l->lock); keep(l);
    apple.nw_connection_send(l->line, data, ordinary, true, ^(nw_error_t e) {
      pthread_mutex_lock(&l->lock); went_wrong(l, e); if (!--*done) free((void *)done);
      pthread_cond_broadcast(&l->news); pthread_mutex_unlock(&l->lock); leave(l);
    });
    dispatch_release(data);
    while (*done == 2 && !r) {
      if (l->stopped) r = failed(EBADF, "", "the connection is closed");
      else if (l->error) r = say(l);
      else if (!wait_until(l, end)) r = failed(ETIMEDOUT, "", "timed out");
    }
    if (!r && l->error) r = say(l);
    if (!--*done) free((void *)done);
    pthread_mutex_unlock(&l->lock);
    p += k; n -= k;
  }
  return r;
}
static void tls_finish(void *t) { apple.nw_connection_send(((Link *)t)->line, 0, last, true, ^(nw_error_t e) { (void)e; }); }
static void tls_stop(void *t) { Link *l = t; pthread_mutex_lock(&l->lock); l->stopped = 1; pthread_cond_broadcast(&l->news); pthread_mutex_unlock(&l->lock); }
static void tls_end(void *t) {
  Link *l = t; apple.nw_connection_cancel(l->line);
  // The program may end next, and what it wrote has to leave before.
  pthread_mutex_lock(&l->lock); int64_t end = rt_clock_mono() + 1000000000;
  while (!l->gone && wait_until(l, end)) {}
  pthread_mutex_unlock(&l->lock); leave(l);
}
static const char *tls_peer(void *t) { return ((Link *)t)->peer; }
static const Tls how = {tls_read, tls_write, tls_finish, tls_stop, tls_end, tls_peer};

// The certificates in the file that SSL_CERT_FILE names, which count next to those of the system
static CFArrayRef own_roots(void) {
  const char *path = getenv("SSL_CERT_FILE"); FILE *f = path ? fopen(path, "r") : 0; if (!f) return 0;
  CFMutableDataRef all = apple.CFDataCreateMutable(0, 0); char b[4096]; size_t n; CFArrayRef r = 0;
  while ((n = fread(b, 1, sizeof b, f)) > 0) apple.CFDataAppendBytes(all, (UInt8 *)b, n);
  fclose(f);
  SecExternalFormat form = kSecFormatPEMSequence; SecExternalItemType kind = kSecItemTypeCertificate;
  if (apple.SecItemImport(all, 0, &form, &kind, 0, 0, 0, &r)) r = 0;
  apple.CFRelease(all); return r;
}
static bool trusted(Link *l, sec_trust_t given) {
  SecTrustRef t = apple.sec_trust_copy_ref(given); CFStringRef name = apple.CFStringCreateWithCString(0, l->name, kCFStringEncodingUTF8);
  SecPolicyRef rules = apple.SecPolicyCreateSSL(true, name); CFErrorRef e = 0;
  bool ok = name && rules && !apple.SecTrustSetPolicies(t, rules) && !apple.SecTrustSetAnchorCertificates(t, l->roots) && !apple.SecTrustSetAnchorCertificatesOnly(t, false) && apple.SecTrustEvaluateWithError(t, &e);
  if (!ok) {
    CFStringRef s = e ? apple.CFErrorCopyDescription(e) : 0; pthread_mutex_lock(&l->lock);
    if (!s || !apple.CFStringGetCString(s, l->refused, sizeof l->refused, kCFStringEncodingUTF8)) strcpy(l->refused, "it is not valid for this host");
    pthread_mutex_unlock(&l->lock); if (s) apple.CFRelease(s);
  }
  if (e) apple.CFRelease(e);
  if (rules) apple.CFRelease(rules);
  if (name) apple.CFRelease(name);
  apple.CFRelease(t); return ok;
}
static void find_peer(Link *l) {
  nw_path_t path = apple.nw_connection_copy_current_path(l->line); nw_endpoint_t e = path ? apple.nw_path_copy_effective_remote_endpoint(path) : 0;
  if (e && apple.nw_endpoint_get_type(e) == nw_endpoint_type_address) {
    char *a = apple.nw_endpoint_copy_address_string(e), *p = apple.nw_endpoint_copy_port_string(e);
    snprintf(l->peer, sizeof l->peer, strchr(a, ':') ? "[%s]:%s" : "%s:%s", a, p); free(a); free(p);
  }
  if (e) apple.nw_release(e);
  if (path) apple.nw_release(path);
}
int64_t rt_tls_connect(Str *host, int64_t port, int64_t ns) {
  static pthread_once_t once = PTHREAD_ONCE_INIT; pthread_once(&once, prepare);
  if (!loaded) { rt_net_failed(ENOSYS, "encrypted connections need macOS 14 or newer"); return 0; }
  rt_net_failed(0, 0);  // forgets the error of the call before
  if (port < 1 || port > 65535) { rt_net_failed(EINVAL, "a port is a number from 1 to 65535"); return 0; }
  if (!host->n || memchr(host->p, 0, host->n)) { rt_net_failed(EINVAL, "not a host name"); return 0; }
  int fd = open("/dev/null", O_RDWR | O_CLOEXEC); if (fd < 0) { rt_net_failed(errno, 0); return 0; }  // its place among the open connections
  Link *l = calloc(1, sizeof *l); char number[8]; snprintf(number, sizeof number, "%d", (int)port);
  if (!l || !(l->name = strndup(host->p, host->n))) { fputs("out of memory\n", stderr); exit(1); }
  pthread_mutex_init(&l->lock, 0); pthread_cond_init(&l->news, 0); l->ns = ns; l->uses = 1; l->roots = own_roots();
  l->queue = dispatch_queue_create("water", DISPATCH_QUEUE_SERIAL);
  nw_endpoint_t to = apple.nw_endpoint_create_host(l->name, number);
  // Certificates have names without the dot that may end a full name.
  size_t n = strlen(l->name); if (n > 1 && l->name[n - 1] == '.') l->name[n - 1] = 0;
  nw_parameters_t ways = apple.nw_parameters_create_secure_tcp(^(nw_protocol_options_t o) {
    sec_protocol_options_t s = apple.nw_tls_copy_sec_protocol_options(o);
    apple.sec_protocol_options_set_min_tls_protocol_version(s, tls_protocol_version_TLSv12);
    // Without this, the framework refuses the same certificates, but does not say what is wrong with them.
    apple.sec_protocol_options_set_verify_block(s, ^(sec_protocol_metadata_t m, sec_trust_t t, sec_protocol_verify_complete_t complete) { (void)m; complete(trusted(l, t)); }, l->queue);
    apple.sec_release(s);
  }, ^(nw_protocol_options_t o) { apple.nw_tcp_options_set_no_delay(o, true); });
  apple.nw_parameters_set_prefer_no_proxy(ways, true);
  l->line = apple.nw_connection_create(to, ways); apple.nw_release(to); apple.nw_release(ways);
  apple.nw_connection_set_queue(l->line, l->queue); keep(l);
  apple.nw_connection_set_state_changed_handler(l->line, ^(nw_connection_state_t state, nw_error_t e) {
    pthread_mutex_lock(&l->lock);
    if (state == nw_connection_state_ready) l->open = 1;
    if (e) went_wrong(l, e);
    if (state == nw_connection_state_cancelled) l->gone = 1;
    pthread_cond_broadcast(&l->news); pthread_mutex_unlock(&l->lock);
    if (state == nw_connection_state_cancelled) leave(l);
  });
  int64_t end = until(l);
  pthread_mutex_lock(&l->lock); apple.nw_connection_start(l->line); int r = 0;
  while (!l->open && !r) { if (l->error) r = say(l); else if (!wait_until(l, end)) r = failed(ETIMEDOUT, "", "timed out"); }
  pthread_mutex_unlock(&l->lock);
  if (r) { apple.nw_connection_cancel(l->line); leave(l); close(fd); return 0; }
  find_peer(l); return rt_net_add(fd, &how, l);
}
#endif
