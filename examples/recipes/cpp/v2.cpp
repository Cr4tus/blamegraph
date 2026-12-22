#include <cstdint>
#include <cstdio>
#include <vector>

__attribute__((noinline)) static uint64_t checksum(const std::vector<uint8_t> &d) {
  uint64_t acc = 0;
  for (uint8_t b : d) acc = acc * 31 + b;
  return acc;
}

__attribute__((noinline)) static uint64_t process(const std::vector<uint8_t> &d, uint64_t round) {
  uint64_t first = checksum(d);
  __asm__ volatile("" ::: "memory");
  return ((first + checksum(d)) / 2) ^ round;
}

int main() {
  std::vector<uint8_t> data(4000000);
  for (size_t i = 0; i < data.size(); i++) data[i] = static_cast<uint8_t>(i % 251);
  uint64_t total = 0;
  for (uint64_t round = 0; round < 150; round++) total += process(data, round);
  std::printf("%llu\n", static_cast<unsigned long long>(total));
}
