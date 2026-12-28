module Shelf

open Cart
open Order

let pick () : Cart = // [[function pick]]
    Cart() // [[calls Cart]]

let sweep (waiting: Order list) (last: Order option) = // [[function sweep]]
    for each in waiting do
        each.Validate() |> ignore // [[calls Order.Validate]]
    waiting |> List.iter (fun each -> each.Validate() |> ignore) // [[calls Order.Validate]]
    let picked = pick () // [[calls pick]]
    picked.Validate() |> ignore // [[calls Cart.Validate]]
    match last with
    | Some found -> found.Validate() |> ignore // [[calls Order.Validate]]
    | None -> ()
