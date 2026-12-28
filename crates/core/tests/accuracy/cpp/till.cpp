#include <string>
#include <vector>

#include "cart.hpp"

namespace shop {

class Order;

void ring(const std::string& name) {} // [[function ring]]

void ring(int count) {} // [[function ring]]

void ring(const Base& base) {} // [[function ring]]

class Till { // [[class Till]]
public:
    void take(const Order& order) {} // [[function Till.take]]

    void take(const Base& base) {} // [[function Till.take]]

    void take(const std::string& name) {} // [[function Till.take]]

    void take(int count) {} // [[function Till.take]]

    void take(const char* name, bool now) {} // [[function Till.take]]

    void take(int count, bool now) {} // [[function Till.take]]

    void take(const std::vector<Order>& orders) {} // [[function Till.take]]

    void open(Cart& cart, const Order& order, std::string note, int count, std::vector<Order> orders) { // [[function Till.open]]
        take(order); // [[calls Till.take#1]]
        take(cart); // [[calls Till.take#2]]
        take(note); // [[calls Till.take#3]]
        take("now"); // [[calls Till.take#3]]
        take(count); // [[calls Till.take#4]]
        take(-3); // [[calls Till.take#4]]
        take("now", true); // [[calls Till.take#5]]
        take(count, count > 3); // [[calls Till.take#6]]
        take(orders); // [[calls Till.take#7]]
        take(Cart::create()); // [[calls Till.take#2; calls Cart.create]]
        take(orders[0]); // [[calls Till.take#1]]
        ring(note); // [[calls ring#1]]
        ring(3); // [[calls ring#2]]
        ring(cart); // [[calls ring#3]]
    }
};

} // namespace shop
