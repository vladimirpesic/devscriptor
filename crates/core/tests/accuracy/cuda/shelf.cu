#include <vector>

#include "cart.hpp"

struct Shelf { // [[struct Shelf]]
    shop::Cart *current;
    std::vector<shop::Cart> waiting;

    __host__ void sweep() { // [[function Shelf.sweep]]
        current->validate(); // [[calls Cart.validate]]
        for (auto &each : waiting) {
            each.validate(); // [[calls Cart.validate]]
        }
    }
};
