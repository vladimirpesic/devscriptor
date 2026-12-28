package shop

class Order { // [[class Order]]
  def checkout(): Boolean = { // [[function Order.checkout]]
    this.validate() // [[calls Order.validate]]
  }

  def validate(): Boolean = true // [[function Order.validate]]

  def clear(): Unit = () // [[function Order.clear]]

  def mkString(separator: String): String = separator // [[function Order.mkString]]
}
