module Main

open System.IO
open Cart

let ReadAllText name = // [[function ReadAllText]]
    name

let run (given: Cart) = // [[function run]]
    computeTotal MaxItems |> ignore // [[calls computeTotal; reads MaxItems]]
    let basket = Cart() // [[calls Cart]]
    basket.Checkout() |> ignore // [[calls Cart.Checkout]]
    given.Validate() |> ignore // [[calls Cart.Validate]]
    Cart.Create().Validate() |> ignore // [[calls Cart.Create; calls Cart.Validate]]
    let names = System.Collections.Generic.List<int>()
    names.Clear()
    "a, b".Replace(",", " and also with a long separator that goes on ").ToUpper().Trim() |> ignore
    File.ReadAllText("a") |> ignore
    ReadAllText "a" // [[calls ReadAllText]]
