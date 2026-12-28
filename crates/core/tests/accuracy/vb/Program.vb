Imports System.Collections.Generic
Imports System.IO

Public Class Program ' [[class Program]]
    Shared Function ReadAllText(name As String) As String ' [[function Program.ReadAllText]]
        Return name
    End Function

    Shared Sub Run(given As Cart, payable As IPayable) ' [[function Program.Run]]
        Cart.ComputeTotal(Cart.MaxItems) ' [[calls Cart.ComputeTotal; reads Cart.MaxItems]]
        Dim basket As New Cart() ' [[calls Cart]]
        basket.Checkout() ' [[calls Cart.Checkout]]
        given.Validate() ' [[calls Cart.Validate]]
        Cart.Create().Validate() ' [[calls Cart.Create; calls Cart.Validate]]
        payable.Pay() ' [[calls IPayable.Pay]]
        Dim names As New List(Of String)()
        names.Clear()
        names.Distinct().ToList().Where(Function(name) name IsNot Nothing AndAlso name.Length > 1).Count()
        File.ReadAllText("a")
        ReadAllText("a") ' [[calls Program.ReadAllText]]
    End Sub
End Class
