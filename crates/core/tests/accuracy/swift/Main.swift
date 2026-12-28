import Foundation

func contents(_ name: String) -> String { // [[function contents]]
    return name
}

func run(given: Cart?, payable: Payable) { // [[function run]]
    _ = computeTotal(maxItems) // [[calls computeTotal; reads maxItems]]
    let basket = Cart() // [[calls Cart]]
    _ = basket.checkout() // [[calls Cart.checkout]]
    given?.validate() // [[calls Cart.validate]]
    Cart.create().validate() // [[calls Cart.create; calls Cart.validate]]
    _ = payable.pay() // [[calls Payable.pay]]
    var names = ["a"]
    names.removeAll()
    _ = names
        .map { name in name.uppercased() }
        .filter { name in name.count > 1 }
        .joined(separator: ",")
    _ = FileManager.default.contents(atPath: "a")
    _ = contents("a") // [[calls contents]]
}
