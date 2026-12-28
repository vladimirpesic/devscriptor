package shop

import kotlin.io.path.Path
import kotlin.io.path.readText

fun trim(name: String): String { // [[function trim]]
    return name
}

fun run(given: Cart?, payable: Payable) { // [[function run]]
    computeTotal(MAX_ITEMS) // [[calls computeTotal; reads MAX_ITEMS]]
    val basket = Cart() // [[calls Cart]]
    basket.checkout() // [[calls Cart.checkout]]
    given?.validate() // [[calls Cart.validate]]
    newCart().validate() // [[calls newCart; calls Cart.validate]]
    payable.pay() // [[calls Payable.pay]]
    val names = mutableListOf("a")
    names.clear()
    names
        .map { name -> name.trim() }
        .filter { name -> name.length > 1 }
        .count()
    Path("a").readText()
    trim("a") // [[calls trim]]
}
