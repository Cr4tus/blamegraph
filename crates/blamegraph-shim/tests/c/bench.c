/* Time 300 thousand malloc/free pairs at a call depth of about 8, single thread. Prints
 * nanoseconds per pair. */
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#define N 300000

__attribute__((noinline)) static void level(int d) {
    if (d > 0) { level(d - 1); __asm__ volatile("" ::: "memory"); return; }
    void *p = malloc(64);
    __asm__ volatile("" : : "r"(p) : "memory");
    free(p);
}

int main(void) {
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    for (int i = 0; i < N; i++) level(8);
    clock_gettime(CLOCK_MONOTONIC, &b);
    double ns = (b.tv_sec - a.tv_sec) * 1e9 + (b.tv_nsec - a.tv_nsec);
    printf("%.1f\n", ns / N);
    return 0;
}
