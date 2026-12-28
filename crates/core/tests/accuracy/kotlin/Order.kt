package shop

class Order { // [[class Order]]
    fun checkout(): Boolean { // [[function Order.checkout]]
        return this.validate() // [[calls Order.validate]]
    }

    fun validate(): Boolean { // [[function Order.validate]]
        return true
    }

    fun clear() {} // [[function Order.clear]]

    fun count(): Int { // [[function Order.count]]
        return 0
    }
}
