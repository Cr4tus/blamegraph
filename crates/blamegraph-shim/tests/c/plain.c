/* Allocates from one function; used for the dynamic, static and musl builds. */
#include <stdio.h>
#include <stdlib.h>

__attribute__((noinline, used)) void make_blocks(void) {
    for (int i = 0; i < 1000; i++) { void *p = malloc(128); __asm__ volatile("" : : "r"(p) : "memory"); free(p); }
}

int main(void) { make_blocks(); puts("ok"); return 0; }
