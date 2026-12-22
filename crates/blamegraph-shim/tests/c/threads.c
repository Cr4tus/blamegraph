/* Many threads allocating and freeing at once. */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>

#define THREADS 8
#define ITER 20000

__attribute__((noinline, used)) void worker_alloc(void) {
    void *p = malloc(64);
    if (!p) abort();
    __asm__ volatile("" : : "r"(p) : "memory");
    free(p);
}

static void *worker(void *arg) {
    (void)arg;
    for (int i = 0; i < ITER; i++) worker_alloc();
    return NULL;
}

int main(void) {
    pthread_t t[THREADS];
    for (int i = 0; i < THREADS; i++) pthread_create(&t[i], NULL, worker, NULL);
    for (int i = 0; i < THREADS; i++) pthread_join(t[i], NULL);
    puts("ok");
    return 0;
}
