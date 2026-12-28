module Order

type Order() = // [[class Order]]
    member x.Checkout() = // [[function Order.Checkout]]
        x.Validate() // [[calls Order.Validate]]

    member x.Validate() = // [[function Order.Validate]]
        true

    member x.Clear() = // [[function Order.Clear]]
        ()

    member x.Trim() = // [[function Order.Trim]]
        ""
