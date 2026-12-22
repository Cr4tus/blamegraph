/* A parent that forks (child exits normally and runs exit handlers) and execs a program
 * (which runs under the shim too). Each process must report only its own allocations. */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>

__attribute__((noinline, used)) void parent_alloc(void) { for (int i = 0; i < 10; i++) free(malloc(100)); }
__attribute__((noinline, used)) void child_alloc(void) { for (int i = 0; i < 5; i++) free(malloc(200)); }

int main(void) {
    parent_alloc();
    pid_t pid = fork();
    if (pid == 0) { child_alloc(); exit(0); }
    int st;
    waitpid(pid, &st, 0);
    pid = fork();
    if (pid == 0) { execl("/bin/echo", "echo", "exec'd", (char *)NULL); _exit(127); }
    waitpid(pid, &st, 0);
    puts("ok");
    return 0;
}
