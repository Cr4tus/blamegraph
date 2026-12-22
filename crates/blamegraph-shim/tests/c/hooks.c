/* Calls every allocation function the shim hooks a known number of times, each from its own
 * non-inlined function, and checks the results the application sees. The test then reads the
 * report and checks the counts per function. */
#define _GNU_SOURCE
#include <errno.h>
#include <malloc.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define NOINLINE __attribute__((noinline, used))
#define N 7

static void *sink[N];

#define CHECK(c) do { if (!(c)) { fprintf(stderr, "check failed: %s (line %d)\n", #c, __LINE__); exit(1); } } while (0)

NOINLINE void do_malloc(void) { for (int i = 0; i < N; i++) { sink[i] = malloc(100); CHECK(sink[i]); } for (int i = 0; i < N; i++) free(sink[i]); }
NOINLINE void do_calloc(void) { for (int i = 0; i < N; i++) { char *p = calloc(10, 30); CHECK(p && p[299] == 0); free(p); } }
NOINLINE void do_realloc(void) {
    char *p = NULL;
    for (int i = 0; i < N; i++) { p = realloc(p, 1000 * (i + 1)); CHECK(p); }
    free(p);
    /* realloc(p, 0) frees in glibc and must not be counted. */
    p = malloc(8); CHECK(p); p = realloc(p, 0); free(p);
}
NOINLINE void do_reallocarray(void) {
    char *p = NULL;
    for (int i = 0; i < N; i++) { p = reallocarray(p, 50, i + 1); CHECK(p); }
    free(p);
    errno = 0;
    volatile size_t huge = SIZE_MAX / 2; /* volatile: the compiler would warn about the overflow */
    CHECK(reallocarray(NULL, huge, 4) == NULL && errno == ENOMEM);
}
NOINLINE void do_memalign(void) { for (int i = 0; i < N; i++) { void *p = memalign(256, 300); CHECK(p && ((uintptr_t)p % 256) == 0); free(p); } }
NOINLINE void do_aligned_alloc(void) { for (int i = 0; i < N; i++) { void *p = aligned_alloc(128, 512); CHECK(p && ((uintptr_t)p % 128) == 0); free(p); } }
NOINLINE void do_posix_memalign(void) {
    for (int i = 0; i < N; i++) { void *p = NULL; CHECK(posix_memalign(&p, 64, 640) == 0 && ((uintptr_t)p % 64) == 0); free(p); }
    void *q = (void *)1;
    CHECK(posix_memalign(&q, 3, 10) == EINVAL);      /* not a power of two */
    CHECK(posix_memalign(&q, 2, 10) == EINVAL);      /* smaller than a pointer */
    CHECK(q == (void *)1);                           /* untouched on failure */
}
NOINLINE void do_valloc(void) { for (int i = 0; i < N; i++) { void *p = valloc(1500); CHECK(p && ((uintptr_t)p % 4096) == 0); free(p); } }
NOINLINE void do_pvalloc(void) { for (int i = 0; i < N; i++) { void *p = pvalloc(10); CHECK(p && ((uintptr_t)p % 4096) == 0); CHECK(malloc_usable_size(p) >= 4096); free(p); } }

int main(void) {
    do_malloc(); do_calloc(); do_realloc(); do_reallocarray(); do_memalign();
    do_aligned_alloc(); do_posix_memalign(); do_valloc(); do_pvalloc();
    puts("ok");
    return 0;
}
