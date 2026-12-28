package shop

interface Finder { // [[interface Finder]]
    fun find(name: String, exact: Boolean = false): Order // [[function Finder.find]]
}

class Ledger(val rows: MutableMap<String, Order>) : Finder, MutableMap<String, Order> by rows { // [[class Ledger; implements Finder]]
    override fun find(name: String, exact: Boolean): Order { // [[function Ledger.find]]
        return get(name) ?: rows.values.first()
    }

    fun first(): Order = find("a") // [[function Ledger.first; calls Ledger.find]]
}

class Row(private val cells: List<String>) { // [[class Row]]
    fun get(name: String): String = cells.first() // [[function Row.get]]
}

fun found(ledger: Ledger, finder: Finder): Order { // [[function found]]
    finder.find("b") // [[calls Finder.find]]
    return ledger.find("c") // [[calls Ledger.find]]
}

class Rows(val map: MutableMap<String, Order>) : Finder,
    MutableMap<String, Order>
    by map { // [[class Rows; implements Finder]]

    constructor(row: Row) : this(HashMap()) // [[function Rows.constructor]]

    override fun find(name: String, exact: Boolean): Order = get(name)!! // [[function Rows.find]]

    fun last(row: Row): String { // [[function Rows.last]]
        val name = row.get("a") // [[calls Row.get]]
        return name
    }
}

class Shelf(val order: Order) : Finder { // [[class Shelf; implements Finder]]
    override fun find(name: String, exact: Boolean): Order = order // [[function Shelf.find]]
}

fun shelved(order: Order): Order = Shelf(order).find("d") // [[function shelved; calls Shelf; calls Shelf.find]]
