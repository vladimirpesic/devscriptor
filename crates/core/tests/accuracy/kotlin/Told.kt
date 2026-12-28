package shop

data class Told(val first: Cart, val last: Order) // [[class Told]]

fun told(it: Any, all: Told) { // [[function told]]
    if (it is Cart && it.validate()) { // [[calls Cart.validate]]
        it.validate() // [[calls Cart.validate]]
    }
    when (it) {
        is Order -> it.validate() // [[calls Order.validate]]
        is Cart -> it.validate() // [[calls Cart.validate]]
    }
    val (first, last) = all
    first.validate() // [[calls Cart.validate]]
    last.validate() // [[calls Order.validate]]
}
