let maxItems = 10 // [[constant maxItems]]

func computeTotal(_ count: Int) -> Int { // [[function computeTotal]]
    return count + maxItems // [[reads maxItems]]
}

protocol Payable { // [[interface Payable]]
    func pay() -> Int // [[function Payable.pay]]
}

class Base { // [[class Base]]
    func describe() -> String { // [[function Base.describe]]
        return "base"
    }
}

class Cart: Base, Payable { // [[class Cart; extends Base; implements Payable]]
    static func create() -> Cart { // [[function Cart.create]]
        return Cart() // [[calls Cart]]
    }

    func checkout() -> String { // [[function Cart.checkout]]
        self.validate() // [[calls Cart.validate]]
        _ = pay() // [[calls Cart.pay]]
        return self.describe() // [[calls Base.describe]]
    }

    @discardableResult
    func validate() -> Bool { // [[function Cart.validate]]
        return true
    }

    func pay() -> Int { // [[function Cart.pay]]
        return 1
    }
}
