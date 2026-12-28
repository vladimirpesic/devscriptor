struct Order { // [[struct Order]]
    func checkout() -> Bool { // [[function Order.checkout]]
        return self.validate() // [[calls Order.validate]]
    }

    func validate() -> Bool { // [[function Order.validate]]
        return true
    }

    func removeAll() {} // [[function Order.removeAll]]

    func joined(separator: String) -> String { // [[function Order.joined]]
        return separator
    }
}
