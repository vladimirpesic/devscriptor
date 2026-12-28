#include "poller.h"

int epoll_ctl(int queue, int what) { // [[function epoll_ctl]]
    return queue + what;
}
