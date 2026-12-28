#include "cart.h"

static const char *label(void) { // [[function label]]
    return "cart";
}

int compute_total(int count) { // [[function compute_total]]
    return count + MAX_ITEMS;
}

int cart_checkout(struct cart *cart) { // [[function cart_checkout]]
    label(); // [[calls label@cart]]
    return cart->validate(cart);
}
