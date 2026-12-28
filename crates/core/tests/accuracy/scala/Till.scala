package shop

class Till { // [[class Till]]
  def take(order: Order): Unit = () // [[function Till.take]]

  def take(base: Base): Unit = () // [[function Till.take]]

  def take(name: String): Unit = () // [[function Till.take]]

  def take(count: Int): Unit = () // [[function Till.take]]

  def take(name: String, now: Boolean): Unit = () // [[function Till.take]]

  def take(orders: List[Order]): Unit = () // [[function Till.take]]

  def open(cart: Cart, order: Order, note: String, count: Int, orders: List[Order]): Unit = { // [[function Till.open]]
    take(order) // [[calls Till.take#1]]
    take(cart) // [[calls Till.take#2]]
    take(note) // [[calls Till.take#3]]
    take("now") // [[calls Till.take#3]]
    take(count) // [[calls Till.take#4]]
    take(3) // [[calls Till.take#4]]
    take(note, now = true) // [[calls Till.take#5]]
    take(orders) // [[calls Till.take#6]]
    take(new Order()) // [[calls Till.take#1; calls Order]]
    take(orders.head) // [[calls Till.take#1]]
  }
}
