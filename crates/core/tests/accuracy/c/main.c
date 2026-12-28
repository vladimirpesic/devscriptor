#include <stdio.h>

#include "cart.h"

int run(struct cart *given) { // [[function run]]
    compute_total(MAX_ITEMS); // [[calls compute_total]]
    given->validate(given);
    printf("%d", cart_checkout(given)); // [[calls cart_checkout]]
    return 0;
}
