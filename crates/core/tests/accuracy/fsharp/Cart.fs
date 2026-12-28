module Cart

[<Literal>]
let MaxItems = 10 // [[constant MaxItems]]

let computeTotal count = // [[function computeTotal]]
    count + MaxItems // [[reads MaxItems]]

type IPayable = // [[interface IPayable]]
    abstract member Pay: unit -> int // [[function IPayable.Pay]]

type Base() = // [[class Base]]
    member this.Describe() = "base" // [[function Base.Describe]]

type Cart() = // [[class Cart; extends Base; implements IPayable]]
    inherit Base() // [[calls Base]]

    static member Create() = // [[function Cart.Create]]
        Cart() // [[calls Cart]]

    member this.Checkout() = // [[function Cart.Checkout]]
        this.Validate() |> ignore // [[calls Cart.Validate]]
        this.Describe() // [[calls Base.Describe]]

    member this.Validate() = // [[function Cart.Validate]]
        true

    interface IPayable with
        member this.Pay() = // [[function Cart.Pay]]
            1
