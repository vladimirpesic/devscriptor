package shop

class Shelf(private val current: Cart, private val waiting: List<Order>) { // [[class Shelf]]
    private val named: Map<String, Order> = mapOf() // [[constant Shelf.named]]
    private var last: Order? = null

    fun pick(): Cart = current // [[function Shelf.pick]]

    fun sweep() { // [[function Shelf.sweep]]
        current.validate() // [[calls Cart.validate]]
        waiting[0].validate() // [[calls Order.validate]]
        waiting.first().validate() // [[calls Order.validate]]
        named["a"]?.validate() // [[calls Order.validate; reads Shelf.named]]
        last?.validate() // [[calls Order.validate]]
        for (each in waiting) {
            each.validate() // [[calls Order.validate]]
        }
        waiting.forEach { each -> each.validate() } // [[calls Order.validate]]
        waiting.forEach { it.validate() } // [[calls Order.validate]]
        val picked = pick() // [[calls Shelf.pick]]
        picked.validate() // [[calls Cart.validate]]
        pick().validate() // [[calls Shelf.pick; calls Cart.validate]]
        last?.let { found -> found.validate() } // [[calls Order.validate]]
    }
}
