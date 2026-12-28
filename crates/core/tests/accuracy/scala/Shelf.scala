package shop

class Shelf(current: Cart, waiting: Seq[Order], named: Map[String, Order]) { // [[class Shelf]]
  def pick(): Cart = current // [[function Shelf.pick]]

  def sweep(last: Option[Order]): Unit = { // [[function Shelf.sweep]]
    current.validate() // [[calls Cart.validate]]
    waiting(0).validate() // [[calls Order.validate]]
    waiting.head.validate() // [[calls Order.validate]]
    named("a").validate() // [[calls Order.validate]]
    for (each <- waiting) {
      each.validate() // [[calls Order.validate]]
    }
    waiting.foreach(each => each.validate()) // [[calls Order.validate]]
    waiting.foreach(_.validate()) // [[calls Order.validate]]
    last.foreach(each => each.validate()) // [[calls Order.validate]]
    val picked = pick() // [[calls Shelf.pick]]
    picked.validate() // [[calls Cart.validate]]
    pick().validate() // [[calls Shelf.pick; calls Cart.validate]]
    last match {
      case Some(found) => found.validate() // [[calls Order.validate]]
      case None =>
    }
  }
}
