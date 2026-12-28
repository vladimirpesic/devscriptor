func told(it: Any) { // [[function told]]
    switch it {
    case let cart as Cart:
        cart.validate() // [[calls Cart.validate]]
    case let order as Order:
        order.validate() // [[calls Order.validate]]
    default:
        break
    }
    if let cart = it as? Cart {
        cart.validate() // [[calls Cart.validate]]
    }
}
