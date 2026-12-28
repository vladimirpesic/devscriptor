package shop;

public class Cart extends Base implements Payable { // [[class Cart; extends Base; implements Payable]]
    static final int MAX_ITEMS = 10; // [[constant Cart.MAX_ITEMS]]

    static int computeTotal(int count) { // [[function Cart.computeTotal]]
        return Math.min(count, MAX_ITEMS); // [[reads Cart.MAX_ITEMS]]
    }

    static Cart create() { // [[function Cart.create]]
        return new Cart(); // [[calls Cart]]
    }

    String checkout() { // [[function Cart.checkout]]
        this.validate(); // [[calls Cart.validate]]
        pay(); // [[calls Cart.pay]]
        return describe(); // [[calls Base.describe]]
    }

    boolean validate() { // [[function Cart.validate]]
        return true;
    }

    @Override
    public int pay() { // [[function Cart.pay]]
        return 1;
    }
}
