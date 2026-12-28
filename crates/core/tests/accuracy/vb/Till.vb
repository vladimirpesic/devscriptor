Imports System.Collections.Generic

Public Class Till ' [[class Till]]
    Public Sub Take(order As Order) ' [[function Till.Take]]
    End Sub

    Public Sub Take(item As Base) ' [[function Till.Take]]
    End Sub

    Public Sub Take(name As String) ' [[function Till.Take]]
    End Sub

    Public Sub Take(count As Integer) ' [[function Till.Take]]
    End Sub

    Public Sub Take(name As String, now As Boolean) ' [[function Till.Take]]
    End Sub

    Public Sub Open(cart As Cart, order As Order, note As String, count As Integer) ' [[function Till.Open]]
        Take(order) ' [[calls Till.Take#1]]
        Take(cart) ' [[calls Till.Take#2]]
        Take(note) ' [[calls Till.Take#3]]
        Take("now") ' [[calls Till.Take#3]]
        Take(count) ' [[calls Till.Take#4]]
        Take(3) ' [[calls Till.Take#4]]
        Take(note, now:=True) ' [[calls Till.Take#5]]
        Take(New Order()) ' [[calls Till.Take#1; calls Order]]
        Take(Cart.Create()) ' [[calls Till.Take#2; calls Cart.Create]]
    End Sub
End Class

Public Module Tills ' [[class Tills]]
    Public Function NewTill() As Till ' [[function Tills.NewTill]]
        Return New Till() ' [[calls Till]]
    End Function

    Public Sub Notify(note As String) ' [[function Tills.Notify]]
    End Sub

    Public Sub Run(orders As Order, isOpen As Boolean) ' [[function Tills.Run]]
        Dim newTill = Tills.NewTill() ' [[calls Tills.NewTill]]
        Dim note = "now"
        If Not isOpen Then
            Notify(note) ' [[calls Tills.Notify]]
        End If
        newTill.Take(orders) ' [[calls Till.Take#1]]
        newTill.Take(note) ' [[calls Till.Take#3]]
    End Sub
End Module
