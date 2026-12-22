/* blamegraph_alloc.c - allocation recorder for statically linked C and C++ programs.
 *
 * The LD_PRELOAD shim cannot see static (glibc or musl) binaries. Link this file into the
 * program and wrap the allocator entry points:
 *
 *     cc -O2 -g app.c blamegraph_alloc.c -static -pthread \
 *        -Wl,--wrap=malloc,--wrap=calloc,--wrap=realloc,--wrap=free \
 *        -Wl,--wrap=posix_memalign,--wrap=aligned_alloc,--wrap=memalign -o app
 *
 * (With musl: use musl-gcc in place of cc.) Do not strip the binary. When the environment
 * variable BLAMEGRAPH_ALLOC_OUT names a file, a report is appended to it at exit; otherwise the
 * wrappers only forward. The report format is the one blamegraph-shim and blamegraph-alloc
 * write: "root;...;leaf count bytes" per distinct stack, frames as module+0xoffset.
 *
 * Accounting: every allocation counts once with the requested size; realloc counts as one
 * allocation of the new size; failed calls and realloc(p, 0) are not counted; free is counted
 * in a "# frees" comment line. Stacks are captured with the unwinder of libgcc.
 *
 * Limits: 16384 distinct stacks of up to 32 frames. Licensed under the MIT license.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <pthread.h>
#include <unwind.h>

#define BG_SLOTS (1u << 14)
#define BG_DEPTH 32
#define BG_SKIP 2 /* bg_record and the wrapper */

void *__real_malloc(size_t);
void *__real_calloc(size_t, size_t);
void *__real_realloc(void *, size_t);
void __real_free(void *);
int __real_posix_memalign(void **, size_t, size_t);
void *__real_aligned_alloc(size_t, size_t);
void *__real_memalign(size_t, size_t);

/* Lets blamegraph recognise a program that records itself. Read in the constructor so the
 * linker keeps it. */
static const char bg_marker[] = "BLAMEGRAPH_ALLOC_MARKER_V1";

typedef struct {
    _Atomic uint64_t key; /* 0 empty, 1 being filled, else the hash (>= 2) */
    _Atomic size_t depth;
    _Atomic uint64_t count, bytes;
    _Atomic uintptr_t frames[BG_DEPTH];
} bg_slot;

static bg_slot bg_table[BG_SLOTS];
static _Atomic uint64_t bg_frees, bg_dropped;
static _Atomic int bg_on;
static pid_t bg_pid;
static const char *bg_out;
static __thread int bg_busy;

extern char __executable_start;
extern char _end;

static uint64_t bg_hash(const uintptr_t *f, size_t n) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (size_t i = 0; i < n; i++) {
        h ^= (uint64_t)f[i];
        h *= 0x100000001b3ull;
        h ^= h >> 29;
    }
    return h | 2;
}

static void bg_record_stack(const uintptr_t *f, size_t n, uint64_t bytes) {
    uint64_t hash = bg_hash(f, n);
    size_t i = (size_t)(hash % BG_SLOTS);
    for (size_t probes = 0; probes < BG_SLOTS;) {
        bg_slot *s = &bg_table[i];
        uint64_t key = atomic_load_explicit(&s->key, memory_order_acquire);
        if (key == 0) {
            uint64_t zero = 0;
            if (!atomic_compare_exchange_strong_explicit(&s->key, &zero, 1, memory_order_acquire, memory_order_relaxed))
                continue;
            for (size_t k = 0; k < n; k++) atomic_store_explicit(&s->frames[k], f[k], memory_order_relaxed);
            atomic_store_explicit(&s->depth, n, memory_order_relaxed);
            atomic_store_explicit(&s->key, hash, memory_order_release);
            atomic_fetch_add_explicit(&s->count, 1, memory_order_relaxed);
            atomic_fetch_add_explicit(&s->bytes, bytes, memory_order_relaxed);
            return;
        }
        if (key == 1) continue;
        if (key == hash && atomic_load_explicit(&s->depth, memory_order_relaxed) == n) {
            size_t k = 0;
            while (k < n && atomic_load_explicit(&s->frames[k], memory_order_relaxed) == f[k]) k++;
            if (k == n) {
                atomic_fetch_add_explicit(&s->count, 1, memory_order_relaxed);
                atomic_fetch_add_explicit(&s->bytes, bytes, memory_order_relaxed);
                return;
            }
        }
        i = (i + 1) % BG_SLOTS;
        probes++;
    }
    atomic_fetch_add_explicit(&bg_dropped, 1, memory_order_relaxed);
}

struct bg_walk { uintptr_t frames[BG_DEPTH + BG_SKIP]; size_t n; };

static _Unwind_Reason_Code bg_step(struct _Unwind_Context *ctx, void *arg) {
    struct bg_walk *w = arg;
    if (w->n == BG_DEPTH + BG_SKIP) return _URC_END_OF_STACK;
    uintptr_t ip = _Unwind_GetIP(ctx);
    if (ip == 0) return _URC_END_OF_STACK;
    w->frames[w->n++] = ip;
    return _URC_NO_REASON;
}

__attribute__((noinline)) static void bg_record(size_t bytes) {
    if (!atomic_load_explicit(&bg_on, memory_order_relaxed) || bg_busy) return;
    bg_busy = 1;
    struct bg_walk w = {{0}, 0};
    _Unwind_Backtrace(bg_step, &w);
    size_t skip = w.n < BG_SKIP ? w.n : BG_SKIP;
    bg_record_stack(w.frames + skip, w.n - skip, bytes);
    bg_busy = 0;
}

void *__wrap_malloc(size_t n) { void *p = __real_malloc(n); if (p) bg_record(n); return p; }
void *__wrap_calloc(size_t a, size_t b) { void *p = __real_calloc(a, b); if (p) bg_record(a * b); return p; }
void *__wrap_realloc(void *old, size_t n) { void *p = __real_realloc(old, n); if (p) bg_record(n); return p; }
void __wrap_free(void *p) { if (p && atomic_load_explicit(&bg_on, memory_order_relaxed)) atomic_fetch_add_explicit(&bg_frees, 1, memory_order_relaxed); __real_free(p); }
int __wrap_posix_memalign(void **out, size_t a, size_t n) { int r = __real_posix_memalign(out, a, n); if (r == 0) bg_record(n); return r; }
void *__wrap_aligned_alloc(size_t a, size_t n) { void *p = __real_aligned_alloc(a, n); if (p) bg_record(n); return p; }
void *__wrap_memalign(size_t a, size_t n) { void *p = __real_memalign(a, n); if (p) bg_record(n); return p; }

static const char *bg_module(char *buf, size_t cap) {
    ssize_t n = readlink("/proc/self/exe", buf, cap - 1);
    if (n <= 0) return "unknown";
    buf[n] = 0;
    char *slash = strrchr(buf, '/');
    char *name = slash ? slash + 1 : buf;
    for (char *c = name; *c; c++) if (*c == ' ' || *c == ';') *c = '_';
    return name;
}

static void bg_append(char **buf, size_t *len, size_t *cap, const char *s, size_t n) {
    if (*len + n + 1 > *cap) {
        while (*len + n + 1 > *cap) *cap *= 2;
        *buf = __real_realloc(*buf, *cap);
    }
    memcpy(*buf + *len, s, n);
    *len += n;
}

/* Appends the report to BLAMEGRAPH_ALLOC_OUT. Called at exit; may also be called by hand. */
void blamegraph_alloc_write_report(void) {
    if (!atomic_load(&bg_on) || !bg_out) return;
    bg_busy = 1;
    char modbuf[4096];
    const char *module = bg_module(modbuf, sizeof modbuf);
    /* ET_EXEC executables keep link-time addresses; position-independent ones are relative. */
    const unsigned char *hdr = (const unsigned char *)&__executable_start;
    int fixed = hdr[0] == 0x7f && hdr[1] == 'E' && hdr[16] == 2;
    uintptr_t base = fixed ? 0 : (uintptr_t)&__executable_start;
    size_t cap = 1 << 16, len = 0;
    char *buf = __real_malloc(cap);
    char line[BG_DEPTH * 40 + 64];
    int m = snprintf(line, sizeof line, "# source blamegraph_alloc.c\n# frees %llu\n# dropped %llu\n",
                     (unsigned long long)atomic_load(&bg_frees), (unsigned long long)atomic_load(&bg_dropped));
    bg_append(&buf, &len, &cap, line, (size_t)m);
    for (size_t i = 0; i < BG_SLOTS; i++) {
        bg_slot *s = &bg_table[i];
        if (atomic_load_explicit(&s->key, memory_order_acquire) < 2) continue;
        size_t n = atomic_load(&s->depth), pos = 0;
        for (size_t k = n; k-- > 0;) { /* root first */
            uintptr_t a = atomic_load(&s->frames[k]);
            if (pos) line[pos++] = ';';
            if (a >= (uintptr_t)&__executable_start && a < (uintptr_t)&_end)
                pos += (size_t)snprintf(line + pos, sizeof line - pos, "%s+0x%lx", module, (unsigned long)(a - base));
            else
                pos += (size_t)snprintf(line + pos, sizeof line - pos, "unknown+0x%lx", (unsigned long)a);
        }
        pos += (size_t)snprintf(line + pos, sizeof line - pos, " %llu %llu\n",
                                (unsigned long long)atomic_load(&s->count), (unsigned long long)atomic_load(&s->bytes));
        bg_append(&buf, &len, &cap, line, pos);
    }
    int fd = open(bg_out, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd >= 0) {
        size_t off = 0;
        while (off < len) { ssize_t w = write(fd, buf + off, len - off); if (w <= 0) break; off += (size_t)w; }
        close(fd);
    }
    __real_free(buf);
    bg_busy = 0;
}

static void bg_at_exit(void) {
    /* A forked child inherits this handler; only the activating process reports. */
    if (getpid() == bg_pid) blamegraph_alloc_write_report();
}

static void bg_after_fork_child(void) {
    memset((void *)bg_table, 0, sizeof bg_table);
    atomic_store(&bg_frees, 0);
    atomic_store(&bg_dropped, 0);
    bg_pid = getpid();
}

__attribute__((constructor)) static void bg_init(void) {
    volatile char keep = bg_marker[0];
    (void)keep;
    const char *out = getenv("BLAMEGRAPH_ALLOC_OUT");
    if (!out || !*out) return;
    bg_out = out;
    bg_pid = getpid();
    bg_busy = 1; /* the first unwind may allocate */
    struct bg_walk w = {{0}, 0};
    _Unwind_Backtrace(bg_step, &w);
    bg_busy = 0;
    atexit(bg_at_exit);
    pthread_atfork(0, 0, bg_after_fork_child);
    atomic_store(&bg_on, 1);
}
