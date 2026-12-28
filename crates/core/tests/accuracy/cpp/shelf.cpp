#include <map>
#include <memory>
#include <string>
#include <vector>

#include "cart.hpp"
#include "order.cpp"

namespace shop {

class Shelf { // [[class Shelf]]
public:
    Cart &pick() { return *current_; } // [[function Shelf.pick]]
    void sweep(const std::vector<Order> &several);

private:
    std::unique_ptr<Cart> current_;
    std::vector<Order> waiting_;
    std::map<std::string, Order> named_;
};

void Shelf::sweep(const std::vector<Order> &several) { // [[function Shelf.sweep]]
    current_->validate(); // [[calls Cart.validate]]
    this->current_->validate(); // [[calls Cart.validate]]
    waiting_[0].validate(); // [[calls Order.validate]]
    waiting_.front().validate(); // [[calls Order.validate]]
    named_["a"].validate(); // [[calls Order.validate]]
    for (auto &each : waiting_) {
        each.validate(); // [[calls Order.validate]]
    }
    for (const Order &each : several) {
        each.validate(); // [[calls Order.validate]]
    }
    for (auto &[name, each] : named_) {
        each.validate(); // [[calls Order.validate]]
    }
    auto &picked = pick(); // [[calls Shelf.pick]]
    picked.validate(); // [[calls Cart.validate]]
    pick().validate(); // [[calls Shelf.pick; calls Cart.validate]]
    auto made = std::make_unique<Order>();
    made->validate(); // [[calls Order.validate]]
    auto visit = [](Order &each) { each.validate(); }; // [[calls Order.validate]]
    visit(waiting_[0]);
}

} // namespace shop
