#include <cstdlib>
#include <string>
#include <vector>

#include "cart.hpp"

int abs(const char *name) { // [[function abs]]
    return name != nullptr;
}

void run(shop::Cart *given) { // [[function run]]
    shop::compute_total(shop::kMaxItems); // [[calls compute_total; reads kMaxItems]]
    shop::Cart basket;
    basket.checkout(); // [[calls Cart.checkout]]
    given->validate(); // [[calls Cart.validate]]
    shop::Cart::create().validate(); // [[calls Cart.create; calls Cart.validate]]
    std::vector<std::string> names;
    names.clear();
    std::string("a longer name than fits a short receiver")
        .append(" and more of it")
        .substr(1);
    std::abs(-1);
    abs("a"); // [[calls abs]]
}

__global__ void scale(float *values, float factor) { // [[function scale]]
    values[0] *= factor;
}

void launch(float *values) { // [[function launch]]
    scale<<<1, 1>>>(values, 2.0f); // [[calls scale]]
}
