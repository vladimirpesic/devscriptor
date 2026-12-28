#ifndef CART_H
#define CART_H // [[macro CART_H]]

#define MAX_ITEMS 10 // [[macro MAX_ITEMS]]

struct cart { // [[struct cart]]
    int count;
    int (*validate)(struct cart *cart);
};

int compute_total(int count);
int cart_checkout(struct cart *cart);

#endif
