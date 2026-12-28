package shop

const val MAX_ITEMS = 10 // [[constant MAX_ITEMS]]

fun computeTotal(count: Int): Int { // [[function computeTotal]]
    return count + MAX_ITEMS // [[reads MAX_ITEMS]]
}

interface Payable { // [[interface Payable]]
    fun pay(): Int // [[function Payable.pay]]
}

open class Base { // [[class Base]]
    fun describe(): String { // [[function Base.describe]]
        return "base"
    }
}

class Cart : Base(), Payable { // [[class Cart; extends Base; implements Payable; calls Base]]
    fun checkout(): String { // [[function Cart.checkout]]
        this.validate() // [[calls Cart.validate]]
        pay() // [[calls Cart.pay]]
        return this.describe() // [[calls Base.describe]]
    }

    fun validate(): Boolean { // [[function Cart.validate]]
        return true
    }

    override fun pay(): Int { // [[function Cart.pay]]
        return 1
    }
}

fun newCart(): Cart { // [[function newCart]]
    return Cart() // [[calls Cart]]
}
