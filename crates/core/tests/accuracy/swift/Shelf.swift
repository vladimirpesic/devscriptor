final class Shelf { // [[class Shelf]]
    private let current: Cart // [[constant Shelf.current]]
    private var waiting: [Order] = []
    private var named: [String: Order] = [:]
    private var last: Order?

    init(current: Cart) { // [[function Shelf.init]]
        self.current = current // [[reads Shelf.current]]
    }

    func pick() -> Cart { // [[function Shelf.pick]]
        return current // [[reads Shelf.current]]
    }

    func sweep(given several: Order...) { // [[function Shelf.sweep]]
        current.validate() // [[calls Cart.validate; reads Shelf.current]]
        self.current.validate() // [[calls Cart.validate; reads Shelf.current]]
        waiting[0].validate() // [[calls Order.validate]]
        waiting.first?.validate() // [[calls Order.validate]]
        named["a"]?.validate() // [[calls Order.validate]]
        last?.validate() // [[calls Order.validate]]
        if let found = last {
            found.validate() // [[calls Order.validate]]
        }
        guard let sure = last else { return }
        sure.validate() // [[calls Order.validate]]
        for item in waiting {
            item.validate() // [[calls Order.validate]]
        }
        for item in several {
            item.validate() // [[calls Order.validate]]
        }
        waiting.forEach { item in item.validate() } // [[calls Order.validate]]
        waiting.forEach { $0.validate() } // [[calls Order.validate]]
        let picked = pick() // [[calls Shelf.pick]]
        picked.validate() // [[calls Cart.validate]]
        pick().validate() // [[calls Shelf.pick; calls Cart.validate]]
    }
}
