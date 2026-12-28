class Till { // [[class Till]]
    func take(_ order: Order) {} // [[function Till.take]]

    func take(_ base: Base) {} // [[function Till.take]]

    func take(_ name: String) {} // [[function Till.take]]

    func take(_ count: Int) {} // [[function Till.take]]

    func take(order: Order, now: Bool = true) {} // [[function Till.take]]

    func take(name: String) {} // [[function Till.take]]

    func take(_ orders: [Order]) {} // [[function Till.take]]

    func take(each: (Order) -> Void) {} // [[function Till.take]]

    func open(cart: Cart, order: Order, note: String, count: Int, orders: [Order]) { // [[function Till.open]]
        take(order) // [[calls Till.take#1]]
        take(cart) // [[calls Till.take#2]]
        take(note) // [[calls Till.take#3]]
        take("now") // [[calls Till.take#3]]
        take(count) // [[calls Till.take#4]]
        take(3) // [[calls Till.take#4]]
        take(order: order) // [[calls Till.take#5]]
        take(order: order, now: false) // [[calls Till.take#5]]
        take(name: "now") // [[calls Till.take#6]]
        take(orders) // [[calls Till.take#7]]
        take { $0.removeAll() } // [[calls Till.take#8; calls Order.removeAll]]
        take(Order()) // [[calls Till.take#1; calls Order]]
        take(Cart.create()) // [[calls Till.take#2; calls Cart.create]]
    }
}
