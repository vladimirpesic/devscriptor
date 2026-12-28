package shop;

public class Order { // [[class Order]]
    boolean checkout() { // [[function Order.checkout]]
        return this.validate(); // [[calls Order.validate]]
    }

    boolean validate() { // [[function Order.validate]]
        return true;
    }

    void clear() {} // [[function Order.clear]]

    long count() { // [[function Order.count]]
        return 0;
    }
}
