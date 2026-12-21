#include <stdio.h>
#include <unistd.h>

int main(void)
{
    pid_t pid = getpid();
    if (pid <= 0 || pid != getpid()) {
        fprintf(stderr, "invalid or inconsistent process ID\n");
        return 1;
    }
    puts("getpid passed");
    return 0;
}
