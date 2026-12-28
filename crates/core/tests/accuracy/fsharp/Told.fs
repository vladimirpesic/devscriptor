module Told

open Cart
open Order

let told (it: obj) (all: Order list) = // [[function told]]
    match it with
    | :? Cart as cart -> cart.Validate() |> ignore // [[calls Cart.Validate]]
    | :? Order as order -> order.Validate() |> ignore // [[calls Order.Validate]]
    | _ -> ()
    all |> List.filter (fun one -> one.Validate()) |> List.iter (fun each -> each.Validate() |> ignore) // [[calls Order.Validate]]
