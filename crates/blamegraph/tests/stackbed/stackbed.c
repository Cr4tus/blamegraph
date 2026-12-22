/* A call chain main -> run -> stage_a -> stage_b -> hot, built four ways by the end-to-end
 * tests to see what perf makes of it: with and without frame pointers (-fno-omit-frame-pointer
 * or -fomit-frame-pointer) and with and without debug info (-g). Every function is
 * noinline and none of the calls is a tail call, so the chain is real in the machine code. */
#include <stdint.h>

volatile uint64_t sink;

__attribute__((noinline)) uint64_t hot(uint64_t x, long n) {
    for (long i = 0; i < n; i++) x = x * 6364136223846793005ULL + 1442695040888963407ULL;
    return x;
}
__attribute__((noinline)) uint64_t stage_b(uint64_t x, long n) { return hot(x, n) + 1; }
__attribute__((noinline)) uint64_t stage_a(uint64_t x, long n) { return stage_b(x ^ 3, n) + 2; }
__attribute__((noinline)) uint64_t run(uint64_t x, long n) { return stage_a(x + 5, n) + 3; }

int main(void) {
    uint64_t x = 1;
    for (int i = 0; i < 4; i++) x = run(x, 60000000L);
    sink = x;
    return 0;
}
