package shop

class Till { // [[class Till]]
    fun take(order: Order) {} // [[function Till.take]]

    fun take(base: Base) {} // [[function Till.take]]

    fun take(name: String) {} // [[function Till.take]]

    fun take(count: Int) {} // [[function Till.take]]

    fun take(count: Int, now: Boolean = true) {} // [[function Till.take]]

    fun take(name: String, now: Boolean) {} // [[function Till.take]]

    fun take(orders: List<Order>) {} // [[function Till.take]]

    fun take(each: (Order) -> Unit) {} // [[function Till.take]]

    fun open(cart: Cart, order: Order, note: String, count: Int, orders: List<Order>) { // [[function Till.open]]
        take(order) // [[calls Till.take#1]]
        take(cart) // [[calls Till.take#2]]
        take(note) // [[calls Till.take#3]]
        take("now") // [[calls Till.take#3]]
        take(count) // [[calls Till.take#4]]
        take(3) // [[calls Till.take#4]]
        take(count, now = false) // [[calls Till.take#5]]
        take(now = true, name = note) // [[calls Till.take#6]]
        take(orders) // [[calls Till.take#7]]
        take { it.clear() } // [[calls Till.take#8; calls Order.clear]]
        take(Order()) // [[calls Till.take#1; calls Order]]
        take(newCart()) // [[calls Till.take#2; calls newCart]]
        take(orders[0]) // [[calls Till.take#1]]
    }
}
