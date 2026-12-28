#include "cart.hpp"

namespace shop {

int compute_total(int count) { // [[function compute_total]]
    return count + kMaxItems; // [[reads kMaxItems]]
}

Cart Cart::create() { // [[function Cart.create]]
    return Cart(); // [[calls Cart]]
}

std::string Cart::checkout() { // [[function Cart.checkout]]
    this->validate(); // [[calls Cart.validate]]
    pay(); // [[calls Cart.pay]]
    return this->describe(); // [[calls Base.describe]]
}

bool Cart::validate() { // [[function Cart.validate]]
    return true;
}

int Cart::pay() { // [[function Cart.pay]]
    return 1;
}

} // namespace shop
