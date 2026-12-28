#include <fcntl.h>

#define open _open // [[macro open]]
#define close(file) shut(file) // [[macro close]]

static int round_up(int count) { // [[function round_up]]
    return count + 1;
}

/* For a C library that has none. */
int snprintf(char *to, int size, const char *format) { // [[function snprintf]]
    return round_up(size); // [[calls round_up]]
}

int opened(const char *name) { // [[function opened]]
    return open(name) + close(1); // [[calls close]]
}

TEST_IMPL(dlerror) { // [[function dlerror]]
    return round_up(1); // [[calls round_up]]
}
