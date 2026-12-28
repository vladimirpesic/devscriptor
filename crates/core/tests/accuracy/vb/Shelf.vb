Imports System.Collections.Generic

Public Class Shelf ' [[class Shelf]]
    Private current As New Cart() ' [[calls Cart]]
    Private waiting As List(Of Order)
    Private named As Dictionary(Of String, Order)

    Public Function Pick() As Cart ' [[function Shelf.Pick]]
        Return current
    End Function

    Public Sub Sweep(several() As Order) ' [[function Shelf.Sweep]]
        current.Validate() ' [[calls Cart.Validate]]
        Me.current.Validate() ' [[calls Cart.Validate]]
        waiting(0).Validate() ' [[calls Order.Validate]]
        named("a").Validate() ' [[calls Order.Validate]]
        For Each item As Order In waiting
            item.Validate() ' [[calls Order.Validate]]
        Next
        For Each other In waiting
            other.Validate() ' [[calls Order.Validate]]
        Next
        Dim picked = Pick() ' [[calls Shelf.Pick]]
        picked.Validate() ' [[calls Cart.Validate]]
        Pick().Validate() ' [[calls Shelf.Pick; calls Cart.Validate]]
    End Sub
End Class
