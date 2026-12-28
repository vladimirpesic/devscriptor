package shop

import scala.collection.mutable.ListBuffer
import scala.io.Source

object Main { // [[class Main]]
  def fromFile(name: String): String = name // [[function Main.fromFile]]

  def run(given_ : Cart, payable: Payable): Unit = { // [[function Main.run]]
    Limits.computeTotal(Limits.MaxItems) // [[calls Limits.computeTotal; reads Limits.MaxItems]]
    val basket = new Cart() // [[calls Cart]]
    basket.checkout() // [[calls Cart.checkout]]
    given_.validate() // [[calls Cart.validate]]
    payable.pay() // [[calls Payable.pay]]
    val names = ListBuffer("a")
    names.clear()
    names
      .map(name => name.trim)
      .filter(name => name.length > 1)
      .mkString(",")
    Source.fromFile("a")
    fromFile("a") // [[calls Main.fromFile]]
  }
}
