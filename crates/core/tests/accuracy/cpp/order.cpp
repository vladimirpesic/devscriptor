namespace shop {

struct Order { // [[struct Order]]
    bool checkout() { // [[function Order.checkout]]
        return this->validate(); // [[calls Order.validate]]
    }

    bool validate() { // [[function Order.validate]]
        return true;
    }

    void clear() {} // [[function Order.clear]]

    int substr(int from) { // [[function Order.substr]]
        return from;
    }
};

} // namespace shop
