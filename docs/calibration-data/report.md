# Calibration results

667 trials. Rates are written `rate [95% Clopper-Pearson interval] (events/trials)`.

## ubuntu-22.04

* job 51121893329-1-ubuntu-22.04: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-22.04-1: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-22.04-2: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V74 80-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-22.04-1: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 7763 64-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-22.04-2: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 7763 64-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no

A/A at default thresholds: false positives 0.0% [0.0, 3.7] (0/98), inconclusive 0.0% [0.0, 3.7] (0/98), 0 trials failed to run.

A/A with the sensitive thresholds (cpu only): false positives 0.0% [0.0, 18.5] (0/18).

| Metric family | False-positive rate |
|---|---|
| alloc_bytes | 0.0% [0.0, 19.5] (0/17) |
| alloc_count | 0.0% [0.0, 19.5] (0/17) |
| cpu | 0.0% [0.0, 4.6] (0/79) |
| latency | 0.0% [0.0, 20.6] (0/16) |
| lock | 0.0% [0.0, 70.8] (0/3) |
| wall | 0.0% [0.0, 3.7] (0/98) |

| Scenario | Scale | False positives | Inconclusive | Wall CV median / p90 / max |
|---|---:|---|---|---|
| alloc | 1 | 0.0% [0.0, 19.5] (0/17) | 0.0% [0.0, 19.5] (0/17) | 0.2% / 0.4% / 3.0% |
| cpu | 0.25 | 0.0% [0.0, 16.1] (0/21) | 0.0% [0.0, 16.1] (0/21) | 0.2% / 0.7% / 0.8% |
| cpu | 1 | 0.0% [0.0, 16.1] (0/21) | 0.0% [0.0, 16.1] (0/21) | 0.2% / 0.4% / 0.6% |
| cpu | 4 | 0.0% [0.0, 16.8] (0/20) | 0.0% [0.0, 16.8] (0/20) | 0.1% / 0.3% / 1.7% |
| latency | 1 | 0.0% [0.0, 20.6] (0/16) | 0.0% [0.0, 20.6] (0/16) | 0.2% / 0.9% / 4.1% |
| lock | 1 | 0.0% [0.0, 70.8] (0/3) | 0.0% [0.0, 70.8] (0/3) | 0.7% / 6.4% / 7.8% |

| Thresholds | Injected slowdown of `hot_loop` | Detected | Inconclusive |
|---|---:|---|---|
| default | 2% | 0.0% [0.0, 23.2] (0/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 5% | 0.0% [0.0, 23.2] (0/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 10% | 42.9% [17.7, 71.1] (6/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 20% | 100.0% [73.5, 100.0] (12/12) | 0.0% [0.0, 26.5] (0/12) |
| sensitive | 2% | 81.8% [48.2, 97.7] (9/11) | 0.0% [0.0, 28.5] (0/11) |
| sensitive | 5% | 100.0% [69.2, 100.0] (10/10) | 0.0% [0.0, 30.8] (0/10) |
| sensitive | 10% | 100.0% [69.2, 100.0] (10/10) | 0.0% [0.0, 30.8] (0/10) |
| sensitive | 20% | 100.0% [69.2, 100.0] (10/10) | 0.0% [0.0, 30.8] (0/10) |

| UTC hour | A/A false positives | Median wall CV |
|---:|---|---:|
| 17 | 0.0% [0.0, 5.0] (0/72) | 0.2% |
| 18 | 0.0% [0.0, 13.2] (0/26) | 0.1% |

Between jobs: 5 jobs, median wall CV from 0.1% to 0.3%, 0 with at least one false positive.

## ubuntu-24.04-arm

* job 51121893329-1-ubuntu-24.04-arm: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-24.04-arm-1: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd84, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-24.04-arm-2: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-24.04-arm-1: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-24.04-arm-2: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no

A/A at default thresholds: false positives 0.0% [0.0, 3.3] (0/111), inconclusive 0.0% [0.0, 3.3] (0/111), 0 trials failed to run.

A/A with the sensitive thresholds (cpu only): false positives 0.0% [0.0, 15.4] (0/22).

| Metric family | False-positive rate |
|---|---|
| alloc_bytes | 0.0% [0.0, 16.1] (0/21) |
| alloc_count | 0.0% [0.0, 16.1] (0/21) |
| cpu | 0.0% [0.0, 4.0] (0/90) |
| latency | 0.0% [0.0, 18.5] (0/18) |
| lock | 0.0% [0.0, 70.8] (0/3) |
| wall | 0.0% [0.0, 3.3] (0/111) |

| Scenario | Scale | False positives | Inconclusive | Wall CV median / p90 / max |
|---|---:|---|---|---|
| alloc | 1 | 0.0% [0.0, 16.1] (0/21) | 0.0% [0.0, 16.1] (0/21) | 0.2% / 0.2% / 0.3% |
| cpu | 0.25 | 0.0% [0.0, 14.8] (0/23) | 0.0% [0.0, 14.8] (0/23) | 0.1% / 8.6% / 11.7% |
| cpu | 1 | 0.0% [0.0, 14.8] (0/23) | 0.0% [0.0, 14.8] (0/23) | 0.1% / 0.1% / 0.2% |
| cpu | 4 | 0.0% [0.0, 14.8] (0/23) | 0.0% [0.0, 14.8] (0/23) | 0.1% / 0.1% / 0.2% |
| latency | 1 | 0.0% [0.0, 18.5] (0/18) | 0.0% [0.0, 18.5] (0/18) | 0.1% / 0.1% / 0.2% |
| lock | 1 | 0.0% [0.0, 70.8] (0/3) | 0.0% [0.0, 70.8] (0/3) | 0.0% / 0.1% / 0.1% |

| Thresholds | Injected slowdown of `hot_loop` | Detected | Inconclusive |
|---|---:|---|---|
| default | 2% | 0.0% [0.0, 21.8] (0/15) | 0.0% [0.0, 21.8] (0/15) |
| default | 5% | 0.0% [0.0, 23.2] (0/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 10% | 71.4% [41.9, 91.6] (10/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 20% | 100.0% [76.8, 100.0] (14/14) | 0.0% [0.0, 23.2] (0/14) |
| sensitive | 2% | 76.9% [46.2, 95.0] (10/13) | 0.0% [0.0, 24.7] (0/13) |
| sensitive | 5% | 100.0% [75.3, 100.0] (13/13) | 0.0% [0.0, 24.7] (0/13) |
| sensitive | 10% | 100.0% [75.3, 100.0] (13/13) | 0.0% [0.0, 24.7] (0/13) |
| sensitive | 20% | 100.0% [75.3, 100.0] (13/13) | 0.0% [0.0, 24.7] (0/13) |

| UTC hour | A/A false positives | Median wall CV |
|---:|---|---:|
| 17 | 0.0% [0.0, 4.8] (0/75) | 0.1% |
| 18 | 0.0% [0.0, 9.7] (0/36) | 0.1% |

Between jobs: 5 jobs, median wall CV from 0.1% to 0.1%, 0 with at least one false positive.

## ubuntu-latest

* job 51121893329-1-ubuntu-latest: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-latest-1: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-latest-2: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-latest-1: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, Intel(R) Xeon(R) 6973P-C, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-latest-2: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V74 80-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no

A/A at default thresholds: false positives 0.0% [0.0, 3.6] (0/101), inconclusive 0.0% [0.0, 3.6] (0/101), 0 trials failed to run.

A/A with the sensitive thresholds (cpu only): false positives 0.0% [0.0, 18.5] (0/18).

| Metric family | False-positive rate |
|---|---|
| alloc_bytes | 0.0% [0.0, 17.6] (0/19) |
| alloc_count | 0.0% [0.0, 17.6] (0/19) |
| cpu | 0.0% [0.0, 4.5] (0/80) |
| latency | 0.0% [0.0, 18.5] (0/18) |
| lock | 0.0% [0.0, 70.8] (0/3) |
| wall | 0.0% [0.0, 3.6] (0/101) |

| Scenario | Scale | False positives | Inconclusive | Wall CV median / p90 / max |
|---|---:|---|---|---|
| alloc | 1 | 0.0% [0.0, 17.6] (0/19) | 0.0% [0.0, 17.6] (0/19) | 0.4% / 0.8% / 1.1% |
| cpu | 0.25 | 0.0% [0.0, 16.1] (0/21) | 0.0% [0.0, 16.1] (0/21) | 0.5% / 8.5% / 9.5% |
| cpu | 1 | 0.0% [0.0, 16.8] (0/20) | 0.0% [0.0, 16.8] (0/20) | 0.4% / 0.8% / 2.7% |
| cpu | 4 | 0.0% [0.0, 16.8] (0/20) | 0.0% [0.0, 16.8] (0/20) | 0.2% / 0.4% / 0.4% |
| latency | 1 | 0.0% [0.0, 18.5] (0/18) | 0.0% [0.0, 18.5] (0/18) | 0.5% / 0.8% / 1.0% |
| lock | 1 | 0.0% [0.0, 70.8] (0/3) | 0.0% [0.0, 70.8] (0/3) | 0.3% / 0.6% / 0.6% |

| Thresholds | Injected slowdown of `hot_loop` | Detected | Inconclusive |
|---|---:|---|---|
| default | 2% | 0.0% [0.0, 23.2] (0/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 5% | 0.0% [0.0, 23.2] (0/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 10% | 42.9% [17.7, 71.1] (6/14) | 0.0% [0.0, 23.2] (0/14) |
| default | 20% | 100.0% [75.3, 100.0] (13/13) | 0.0% [0.0, 24.7] (0/13) |
| sensitive | 2% | 50.0% [21.1, 78.9] (6/12) | 0.0% [0.0, 26.5] (0/12) |
| sensitive | 5% | 100.0% [69.2, 100.0] (10/10) | 0.0% [0.0, 30.8] (0/10) |
| sensitive | 10% | 100.0% [66.4, 100.0] (9/9) | 0.0% [0.0, 33.6] (0/9) |
| sensitive | 20% | 100.0% [66.4, 100.0] (9/9) | 0.0% [0.0, 33.6] (0/9) |

| UTC hour | A/A false positives | Median wall CV |
|---:|---|---:|
| 17 | 0.0% [0.0, 5.1] (0/71) | 0.5% |
| 18 | 0.0% [0.0, 11.6] (0/30) | 0.2% |

Between jobs: 5 jobs, median wall CV from 0.2% to 0.5%, 0 with at least one false positive.

## all runners (pooled)

* job 51121893329-1-ubuntu-22.04: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51121893329-1-ubuntu-24.04-arm: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51121893329-1-ubuntu-latest: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-22.04-1: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-22.04-2: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 9V74 80-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-24.04-arm-1: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd84, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-24.04-arm-2: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-latest-1: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51126623683-1-ubuntu-latest-2: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V45 96-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-22.04-1: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 7763 64-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-22.04-2: image ubuntu22 20261213.390.1, kernel 6.8.0-1077-azure, x86_64, AMD EPYC 7763 64-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 6.8.12; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-24.04-arm-1: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-24.04-arm-2: image ubuntu24-arm64 20261213.212.1, kernel 7.0.0-1020-azure, aarch64, 0xd49, 4 CPUs, hypervisor false, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles ok, instructions ok, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-latest-1: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, Intel(R) Xeon(R) 6973P-C, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no
* job 51132895853-1-ubuntu-latest-2: image ubuntu26 20261214.36.1, kernel 7.0.0-1024-azure, x86_64, AMD EPYC 9V74 80-Core Processor, 4 CPUs, hypervisor true, paranoid -1, perf version 7.0.14; events: cpu-clock ok, task-clock ok, cycles no, instructions no, syscalls:sys_enter_futex no

A/A at default thresholds: false positives 0.0% [0.0, 1.2] (0/310), inconclusive 0.0% [0.0, 1.2] (0/310), 0 trials failed to run.

A/A with the sensitive thresholds (cpu only): false positives 0.0% [0.0, 6.2] (0/58).

| Metric family | False-positive rate |
|---|---|
| alloc_bytes | 0.0% [0.0, 6.3] (0/57) |
| alloc_count | 0.0% [0.0, 6.3] (0/57) |
| cpu | 0.0% [0.0, 1.5] (0/249) |
| latency | 0.0% [0.0, 6.8] (0/52) |
| lock | 0.0% [0.0, 33.6] (0/9) |
| wall | 0.0% [0.0, 1.2] (0/310) |

| Scenario | Scale | False positives | Inconclusive | Wall CV median / p90 / max |
|---|---:|---|---|---|
| alloc | 1 | 0.0% [0.0, 6.3] (0/57) | 0.0% [0.0, 6.3] (0/57) | 0.2% / 0.6% / 3.0% |
| cpu | 0.25 | 0.0% [0.0, 5.5] (0/65) | 0.0% [0.0, 5.5] (0/65) | 0.2% / 7.0% / 11.7% |
| cpu | 1 | 0.0% [0.0, 5.6] (0/64) | 0.0% [0.0, 5.6] (0/64) | 0.2% / 0.6% / 2.7% |
| cpu | 4 | 0.0% [0.0, 5.7] (0/63) | 0.0% [0.0, 5.7] (0/63) | 0.1% / 0.3% / 1.7% |
| latency | 1 | 0.0% [0.0, 6.8] (0/52) | 0.0% [0.0, 6.8] (0/52) | 0.2% / 0.7% / 4.1% |
| lock | 1 | 0.0% [0.0, 33.6] (0/9) | 0.0% [0.0, 33.6] (0/9) | 0.3% / 2.1% / 7.8% |

| Thresholds | Injected slowdown of `hot_loop` | Detected | Inconclusive |
|---|---:|---|---|
| default | 2% | 0.0% [0.0, 8.2] (0/43) | 0.0% [0.0, 8.2] (0/43) |
| default | 5% | 0.0% [0.0, 8.4] (0/42) | 0.0% [0.0, 8.4] (0/42) |
| default | 10% | 52.4% [36.4, 68.0] (22/42) | 0.0% [0.0, 8.4] (0/42) |
| default | 20% | 100.0% [91.0, 100.0] (39/39) | 0.0% [0.0, 9.0] (0/39) |
| sensitive | 2% | 69.4% [51.9, 83.7] (25/36) | 0.0% [0.0, 9.7] (0/36) |
| sensitive | 5% | 100.0% [89.4, 100.0] (33/33) | 0.0% [0.0, 10.6] (0/33) |
| sensitive | 10% | 100.0% [89.1, 100.0] (32/32) | 0.0% [0.0, 10.9] (0/32) |
| sensitive | 20% | 100.0% [89.1, 100.0] (32/32) | 0.0% [0.0, 10.9] (0/32) |

| UTC hour | A/A false positives | Median wall CV |
|---:|---|---:|
| 17 | 0.0% [0.0, 1.7] (0/218) | 0.2% |
| 18 | 0.0% [0.0, 3.9] (0/92) | 0.1% |

Between jobs: 15 jobs, median wall CV from 0.1% to 0.5%, 0 with at least one false positive.

