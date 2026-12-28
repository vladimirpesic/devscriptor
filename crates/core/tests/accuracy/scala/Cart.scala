package shop

object Limits { // [[class Limits]]
  val MaxItems = 10 // [[constant Limits.MaxItems]]

  def computeTotal(count: Int): Int = { // [[function Limits.computeTotal]]
    count + MaxItems // [[reads Limits.MaxItems]]
  }
}

trait Payable { // [[interface Payable]]
  def pay(): Int // [[function Payable.pay]]
}

class Base { // [[class Base]]
  def describe(): String = "base" // [[function Base.describe]]
}

class Cart extends Base with Payable { // [[class Cart; extends Base; implements Payable]]
  def checkout(): String = { // [[function Cart.checkout]]
    this.validate() // [[calls Cart.validate]]
    pay() // [[calls Cart.pay]]
    this.describe() // [[calls Base.describe]]
  }

  def validate(): Boolean = true // [[function Cart.validate]]

  def pay(): Int = 1 // [[function Cart.pay]]
}
