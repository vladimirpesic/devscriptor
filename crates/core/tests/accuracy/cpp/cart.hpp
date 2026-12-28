#pragma once

#include <string>

namespace shop {

constexpr int kMaxItems = 10; // [[constant kMaxItems]]

int compute_total(int count);

class Payable { // [[class Payable]]
public:
    virtual int pay() = 0; // [[function Payable.pay]]
};

class Base { // [[class Base]]
public:
    std::string describe() { // [[function Base.describe]]
        return "base";
    }
};

class Cart : public Base, public Payable { // [[class Cart; extends Base; extends Payable]]
public:
    static Cart create();
    std::string checkout();
    bool validate();
    int pay() override;
};

} // namespace shop
