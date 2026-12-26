// Practice world, public. One binary, many roles, hard-linked under random program names by practice.py.
// gcc -O2 -o actor actor.c -lpthread
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#define MB (1 << 20)
static int AC; static char **AV;
static double clk(int c) { struct timespec t; clock_gettime(c, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static double now(void) { return clk(CLOCK_MONOTONIC); }
static void until(double t) { struct timespec s = {(time_t)t, (long)((t - (time_t)t) * 1e9)}; while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &s, 0) == EINTR); }
static volatile double sink; static double kps;
static void loops(long n) { for (long i = 0; i < n; i++) sink += i * 1.7; }
static void burn(double s) { // real processor time, not wall time
    double a = clk(CLOCK_THREAD_CPUTIME_ID), e = a + s, l;
    if (kps == 0) { loops(50000); kps = 50000 / (clk(CLOCK_THREAD_CPUTIME_ID) - a); }
    while ((l = e - clk(CLOCK_THREAD_CPUTIME_ID)) > 2e-6) loops((long)((l > 25e-5 ? 25e-5 : l) * kps) + 1);
}
static __thread unsigned sd;
static double rnd(double a, double b) { if (!sd) sd = (unsigned)(getpid() * 7919 + syscall(SYS_gettid)); return a + (b - a) * (rand_r(&sd) / (RAND_MAX + 1.0)); }
static void die(const char *m) { fprintf(stderr, "%s: %s: %s\n", program_invocation_short_name, m, strerror(errno)); exit(3); }
static const char *S(const char *k, const char *d) { size_t n = strlen(k); for (int i = 2; i < AC; i++) if (!strncmp(AV[i], k, n) && AV[i][n] == '=') return AV[i] + n + 1; return d; }
static double D(const char *k, double d) { const char *s = S(k, 0); return s ? atof(s) : d; }
static void *mem(size_t n) { void *p; if (posix_memalign(&p, 4096, n)) die("memory"); return p; }
static void thr(void *(*f)(void *), long a) { pthread_t t; pthread_attr_t at; pthread_attr_init(&at); pthread_attr_setstacksize(&at, 256 << 10); if (pthread_create(&t, &at, f, (void *)a)) die("thread"); pthread_detach(t); }
static socklen_t adr(struct sockaddr_un *a, const char *n) { memset(a, 0, sizeof *a); a->sun_family = AF_UNIX; strncpy(a->sun_path + 1, n, 100); return offsetof(struct sockaddr_un, sun_path) + 1 + strlen(n); }
static int opn(const char *p, int f) { int d = open(p, f | O_CLOEXEC, 0666); if (d < 0) die(p); return d; }

// what a program can do: burn:ms   disk:file:kb:count   flock:file:hold_us   svc:socket:work_us
typedef struct { char k[8], a[200]; double x, y; int fd; long n; char *buf; } Op;
static int parse(const char *s, Op *o) {
    int n = 0; char *c = strdup(s), *sv;
    for (char *t = strtok_r(c, ",", &sv); t && n < 8; t = strtok_r(0, ",", &sv)) { Op *q = &o[n++]; memset(q, 0, sizeof *q); q->fd = -1; sscanf(t, "%7[^:]:%199[^:]:%lf:%lf", q->k, q->a, &q->x, &q->y); }
    return n;
}
static int client(void) { static int no; int s = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0); struct sockaddr_un a; char b[64]; snprintf(b, 64, "c%d.%d", getpid(), __sync_fetch_and_add(&no, 1)); socklen_t l = adr(&a, b); if (bind(s, (void *)&a, l)) die("bind"); return s; }
static void ask(int s, const char *to, int us) { struct sockaddr_un a; socklen_t l = adr(&a, to); while (sendto(s, &us, 4, 0, (void *)&a, l) < 0) { if (errno == ECONNREFUSED) usleep(10000); else if (errno != EINTR) die("send"); } }
static void doop(Op *o) {
    if (!strcmp(o->k, "burn")) burn(atof(o->a) * 1e-3 * rnd(.7, 1.3));
    else if (!strcmp(o->k, "disk")) {
        size_t b = (size_t)o->x * 1024;
        if (o->fd < 0) { o->fd = opn(o->a, O_RDONLY | O_DIRECT); struct stat st; fstat(o->fd, &st); o->n = st.st_size / b; o->buf = mem(b); }
        for (int i = 0; i < o->y; i++) if (pread(o->fd, o->buf, b, (off_t)rnd(0, o->n) * b) < 0) die("read");
    } else if (!strcmp(o->k, "flock")) { if (o->fd < 0) o->fd = opn(o->a, O_RDWR); while (flock(o->fd, LOCK_EX)); burn(o->x * 1e-6); flock(o->fd, LOCK_UN); }
    else if (!strcmp(o->k, "svc")) { if (o->fd < 0) o->fd = client(); ask(o->fd, o->a, (int)o->x); int r; while (recv(o->fd, &r, 4, 0) < 0); }
    else die(o->k);
}
static double T0, DU, END;
static Op L[8]; static int nl = -1;
static void life(double t) { // ordinary small jobs before and after the bad moment
    if (nl < 0) nl = parse(S("life", ""), L);
    while (nl && now() < t - .25) { until(now() + rnd(.03, .2)); doop(&L[(int)rnd(0, nl)]); }
    until(t);
}
static int victim(void) { // must answer every 16 ms
    Op o[8]; int n = parse(S("ops", ""), o), fr = 0; double work = D("work", 2) * 1e-3; FILE *f = fopen(S("out", "frames.txt"), "w");
    for (int i = 0; i < n; i++) doop(&o[i]);
    for (double next = now() + .016; next < END; fr++) {
        until(next); burn(work * rnd(.6, 1.4)); doop(&o[fr % n]); double e = now(); fprintf(f, "%.6f %.6f %s\n", next, e, o[fr % n].k); next += .016; if (next < e) next = e + .008;
    }
    fclose(f); return 0;
}
static int service(void) { int s = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0); struct sockaddr_un a; socklen_t l = adr(&a, S("sock", "")); if (bind(s, (void *)&a, l)) die("bind"); for (;;) { int us; l = sizeof a; if (recvfrom(s, &us, 4, 0, (void *)&a, &l) != 4) continue; burn(us * 1e-6); sendto(s, &us, 4, MSG_DONTWAIT, (void *)&a, l); } }
static int noise(void) { Op o[8]; int n = parse(S("ops", ""), o); while (now() < END) { until(now() + rnd(.02, .15)); doop(&o[(int)rnd(0, n)]); } return 0; }
static void *hogt(void *x) { while (now() < T0 + DU) burn(.003); return 0; }
static int hog(void) { life(T0); setpriority(PRIO_PROCESS, 0, -15); int n = (int)D("n", 12); for (int i = 1; i < n; i++) thr(hogt, i); hogt(0); setpriority(PRIO_PROCESS, 0, 0); life(END); return 0; }
static int bf;
static void *rd(void *x) { char *b = mem(4 * MB); sd = (unsigned)(long)x * 77 + 1; while (now() < T0 + DU) if (pread(bf, b, 4 * MB, (off_t)rnd(0, 120) * 4 * MB) < 0) die("read"); return 0; }
static int flooddisk(void) { life(T0); bf = opn(S("file", ""), O_RDONLY | O_DIRECT); int n = (int)D("n", 120); for (int i = 1; i < n; i++) thr(rd, i); rd(0); until(now() + .3); life(END); return 0; }
static int hold(void) { int f = opn(S("file", ""), O_RDWR); life(T0); while (flock(f, LOCK_EX)); until(now() + DU); flock(f, LOCK_UN); life(END); return 0; }
static int floodsvc(void) { life(T0); int s = client(); while (now() < T0 + DU) ask(s, S("sock", ""), (int)D("work", 20000)); life(END); return 0; }
int main(int c, char **v) {
    AC = c; AV = v; if (c < 2) return 2;
    prctl(PR_SET_PDEATHSIG, SIGKILL); T0 = D("t", 0); DU = D("d", 0); END = D("end", 0); const char *r = v[1];
    return !strcmp(r, "victim") ? victim() : !strcmp(r, "service") ? service() : !strcmp(r, "noise") ? noise() : !strcmp(r, "hog") ? hog() : !strcmp(r, "flooddisk") ? flooddisk() : !strcmp(r, "hold") ? hold() : !strcmp(r, "floodsvc") ? floodsvc() : 2;
}
