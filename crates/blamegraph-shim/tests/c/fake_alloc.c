/* A tiny allocator library exporting prefixed names, backed by glibc's internal entry points
 * so that the shim does not see these calls a second time through `malloc`. */
#include <stddef.h>

void *__libc_malloc(size_t);
void *__libc_calloc(size_t, size_t);
void *__libc_memalign(size_t, size_t);
void __libc_free(void *);

void *je_malloc(size_t n) { return __libc_malloc(n); }
void je_free(void *p) { __libc_free(p); }
void *_rjem_calloc(size_t a, size_t b) { return __libc_calloc(a, b); }
void _rjem_free(void *p) { __libc_free(p); }
void *mi_malloc(size_t n) { return __libc_malloc(n); }
void mi_free(void *p) { __libc_free(p); }
void *mi_malloc_aligned(size_t n, size_t a) { return __libc_memalign(a, n); }
void *tc_malloc(size_t n) { return __libc_malloc(n); }
void tc_free(void *p) { __libc_free(p); }
void *je_mallocx(size_t n, int f) { (void)f; return __libc_malloc(n); }
void je_sdallocx(void *p, size_t n, int f) { (void)n; (void)f; __libc_free(p); }
