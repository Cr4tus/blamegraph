/* Stands in for an allocator with prefixed entry points (jemalloc built with --with-jemalloc-prefix=je_,
 * mimalloc, tcmalloc): a shared library `libfake.so` defines them and the program calls them.
 * The shim sits in front of the library and must count and forward. */
#include <stdio.h>
#include <stdlib.h>

void *je_malloc(size_t); void je_free(void *); void *_rjem_calloc(size_t, size_t); void _rjem_free(void *);
void *mi_malloc(size_t); void mi_free(void *); void *mi_malloc_aligned(size_t, size_t);
void *tc_malloc(size_t); void tc_free(void *); void *je_mallocx(size_t, int); void je_sdallocx(void *, size_t, int);

__attribute__((noinline, used)) void via_je(void) { for (int i = 0; i < 3; i++) { void *p = je_malloc(10); je_free(p); } }
__attribute__((noinline, used)) void via_rjem(void) { for (int i = 0; i < 4; i++) { void *p = _rjem_calloc(5, 6); _rjem_free(p); } }
__attribute__((noinline, used)) void via_mi(void) { for (int i = 0; i < 5; i++) { void *p = mi_malloc(20); mi_free(p); } void *q = mi_malloc_aligned(64, 32); mi_free(q); }
__attribute__((noinline, used)) void via_tc(void) { for (int i = 0; i < 6; i++) { void *p = tc_malloc(30); tc_free(p); } }
__attribute__((noinline, used)) void via_mallocx(void) { void *p = je_mallocx(77, 0); je_sdallocx(p, 77, 0); }

int main(void) { via_je(); via_rjem(); via_mi(); via_tc(); via_mallocx(); puts("ok"); return 0; }
