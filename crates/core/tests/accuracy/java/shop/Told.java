package shop;

public class Told { // [[class Told]]
    boolean sort(Object it) { // [[function Told.sort]]
        return switch (it) {
            case Cart cart -> cart.validate(); // [[calls Cart.validate]]
            case Order order when order.validate() -> order.validate(); // [[calls Order.validate]]
            default -> false;
        };
    }
}
