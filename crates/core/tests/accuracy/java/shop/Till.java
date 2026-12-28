package shop;

import java.math.BigDecimal;
import java.util.List;

class Till { // [[class Till]]
    private int take;

    void take(Order order) {} // [[function Till.take]]

    void take(Base base) {} // [[function Till.take]]

    void take(String name) {} // [[function Till.take]]

    void take(int count) {} // [[function Till.take]]

    void take(long count, boolean now) {} // [[function Till.take]]

    void take(String name, boolean now) {} // [[function Till.take]]

    void take(List<Order> orders) {} // [[function Till.take]]

    void take(Class<?> kind) {} // [[function Till.take]]

    Till till() { // [[function Till.till]]
        return this;
    }

    void open(Cart cart, Order order, String note, int count, List<Order> orders) { // [[function Till.open]]
        take(order); // [[calls Till.take#1]]
        take(cart); // [[calls Till.take#2]]
        take(note); // [[calls Till.take#3]]
        take("now"); // [[calls Till.take#3]]
        take("now " + count); // [[calls Till.take#3]]
        take(count); // [[calls Till.take#4]]
        take(-3); // [[calls Till.take#4]]
        take(count, true); // [[calls Till.take#5]]
        take(note, count > 3); // [[calls Till.take#6]]
        take(orders); // [[calls Till.take#7]]
        take(Cart.class); // [[calls Till.take#8]]
        take(new Order()); // [[calls Till.take#1; calls Order]]
        take(Cart.create()); // [[calls Till.take#2; calls Cart.create]]
        till().take(orders.get(0)); // [[calls Till.take#1; calls Till.till]]
        Runnable later = new Runnable() {
            @Override
            public void run() { // [[function run]]
                Till.this.take(order); // [[calls Till.take#1]]
            }
        };
        later.run();
    }

    void close(Class<?> kind, Object any) { // [[function Till.close]]
        kind.getName();
        any.getClass().getName();
    }

    String getName() { // [[function Till.getName]]
        return "till";
    }
}
