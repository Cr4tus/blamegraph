/* A CPU-bound program that also allocates; used to build static, musl and dynamic variants. */
#include <stdio.h>
#include <stdlib.h>

__attribute__((noinline)) static unsigned long spin(unsigned long x, unsigned long n) {
    for (unsigned long i = 0; i < n; i++) {
        x = x * 6364136223846793005ul + 1442695040888963407ul;
        x ^= x >> 29;
    }
    return x;
}

__attribute__((noinline, used)) void build_index(int n) {
    for (int i = 0; i < n; i++) { void *p = malloc(64); __asm__ volatile("" : : "r"(p) : "memory"); free(p); }
}

int main(int argc, char **argv) {
    int head = argc > 1 && argv[1][0] == 'h';
    unsigned long r = spin(1, 300000000ul);
    build_index(head ? 3000 : 1000);
    printf("%lu\n", r);
    return 0;
}
