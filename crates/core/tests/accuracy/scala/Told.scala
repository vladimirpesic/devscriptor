package shop

case class Told(first: Cart, last: Order) // [[class Told]]

object Telling { // [[class Telling]]
  def told(it: Any): Unit = it match { // [[function Telling.told]]
    case Told(first, last) =>
      first.validate() // [[calls Cart.validate]]
      last.validate() // [[calls Order.validate]]
    case cart: Cart => cart.validate() // [[calls Cart.validate]]
    case _ =>
  }
}
