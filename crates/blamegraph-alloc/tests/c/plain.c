/* Allocates from one function; built static (glibc and musl) with blamegraph_alloc.c. */
#include <stdio.h>
#include <stdlib.h>

__attribute__((noinline, used)) void make_blocks(void) {
    for (int i = 0; i < 1000; i++) { void *p = malloc(128); __asm__ volatile("" : : "r"(p) : "memory"); free(p); }
}

__attribute__((noinline, used)) void make_more(void) {
    void *p = calloc(4, 25); p = realloc(p, 300); free(p);
}

int main(void) { make_blocks(); make_more(); puts("ok"); return 0; }
