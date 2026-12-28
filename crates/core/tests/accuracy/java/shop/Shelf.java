package shop;

import java.util.List;
import java.util.Map;
import java.util.Optional;

public class Shelf { // [[class Shelf]]
    private Cart current = new Cart(); // [[calls Cart]]
    private List<Order> waiting;
    private Map<String, Order> named;

    Cart pick() { // [[function Shelf.pick]]
        return current;
    }

    Optional<Order> first() { // [[function Shelf.first]]
        return waiting.stream().findFirst();
    }

    void sweep(Order... several) { // [[function Shelf.sweep]]
        current.validate(); // [[calls Cart.validate]]
        this.current.validate(); // [[calls Cart.validate]]
        waiting.get(0).validate(); // [[calls Order.validate]]
        named.get("a").validate(); // [[calls Order.validate]]
        for (Order each : waiting) {
            each.validate(); // [[calls Order.validate]]
        }
        for (var each : several) {
            each.validate(); // [[calls Order.validate]]
        }
        waiting.forEach(each -> each.validate()); // [[calls Order.validate]]
        var picked = pick(); // [[calls Shelf.pick]]
        picked.validate(); // [[calls Cart.validate]]
        pick().validate(); // [[calls Shelf.pick; calls Cart.validate]]
        first().get().validate(); // [[calls Shelf.first; calls Order.validate]]
        first().ifPresent(it -> it.validate()); // [[calls Shelf.first; calls Order.validate]]
        Object any = waiting;
        any.toString();
    }
}
