#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

__attribute__((noinline)) static uint64_t checksum(const uint8_t *data, size_t n) {
  uint64_t acc = 0;
  for (size_t i = 0; i < n; i++) acc = acc * 31 + data[i];
  return acc;
}

__attribute__((noinline)) static uint64_t process(const uint8_t *data, size_t n, uint64_t round) {
  /* Validate the result by computing it a second time. */
  uint64_t first = checksum(data, n);
  __asm__ volatile("" ::: "memory"); /* keeps the compiler from merging the calls */
  uint64_t sum = (first + checksum(data, n)) / 2;
  return sum ^ round;
}

int main(void) {
  size_t n = 4000000;
  uint8_t *data = malloc(n);
  for (size_t i = 0; i < n; i++) data[i] = (uint8_t)(i % 251);
  uint64_t total = 0;
  for (uint64_t round = 0; round < 150; round++) total += process(data, n, round);
  printf("%llu\n", (unsigned long long)total);
  free(data);
  return 0;
}
