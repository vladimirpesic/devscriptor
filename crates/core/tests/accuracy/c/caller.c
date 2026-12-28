#include <dlfcn.h>
#include <fcntl.h>
#include <stdio.h>

#include "poller.h"

/* What others keep to themselves, and what the system has. */
int called(char *to) { // [[function called]]
    snprintf(to, 3, "%d");
    open(to);
    dlerror();
    round_up(2);
    return epoll_ctl(1, 2); // [[calls epoll_ctl]]
}
