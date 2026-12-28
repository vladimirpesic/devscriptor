Public Interface IPayable ' [[interface IPayable]]
    Function Pay() As Integer ' [[function IPayable.Pay]]
End Interface

Public Class Base ' [[class Base]]
    Protected Function Describe() As String ' [[function Base.Describe]]
        Return "base"
    End Function
End Class

Public Class Cart ' [[class Cart; extends Base; implements IPayable]]
    Inherits Base
    Implements IPayable

    Public Const MaxItems As Integer = 10 ' [[constant Cart.MaxItems]]

    Public Shared Function ComputeTotal(count As Integer) As Integer ' [[function Cart.ComputeTotal]]
        Return count + MaxItems ' [[reads Cart.MaxItems]]
    End Function

    Public Shared Function Create() As Cart ' [[function Cart.Create]]
        Return New Cart() ' [[calls Cart]]
    End Function

    Public Function Checkout() As String ' [[function Cart.Checkout]]
        Me.Validate() ' [[calls Cart.Validate]]
        Return Describe() ' [[calls Base.Describe]]
    End Function

    Public Function Validate() As Boolean ' [[function Cart.Validate]]
        Return True
    End Function

    Public Function Pay() As Integer Implements IPayable.Pay ' [[function Cart.Pay]]
        Return 1
    End Function
End Class
