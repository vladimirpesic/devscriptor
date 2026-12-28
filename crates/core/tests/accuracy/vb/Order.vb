Public Class Order ' [[class Order]]
    Public Function Checkout() As Boolean ' [[function Order.Checkout]]
        Return Me.Validate() ' [[calls Order.Validate]]
    End Function

    Public Function Validate() As Boolean ' [[function Order.Validate]]
        Return True
    End Function

    Public Sub Clear() ' [[function Order.Clear]]
    End Sub

    Public Function Count() As Integer ' [[function Order.Count]]
        Return 0
    End Function
End Class
