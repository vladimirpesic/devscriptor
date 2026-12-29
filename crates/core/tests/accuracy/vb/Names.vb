Imports System.Runtime.CompilerServices
Imports Sold = Shop.Billing.Receipt

Namespace Billing
    Public Class Receipt ' [[class Receipt]]
        Public Shared Function Print(copies As Integer) As Receipt ' [[function Receipt.Print; uses Receipt]]
            Return New Receipt() ' [[calls Receipt]]
        End Function

        Public Sub Send() ' [[function Receipt.Send]]
        End Sub

        Public Class Line ' [[class Line]]
        End Class
    End Class

    Public Enum Tender As Byte ' [[enum Tender]]
        Cash
        Card
    End Enum
End Namespace

Public Class Desk ' [[class Desk]]
    Private Enum State ' [[enum State]]
        [New]
        [End]
    End Enum

    Private ReadOnly lines As New List(Of Billing.Receipt.Line) ' [[constant Desk.lines; uses Receipt; uses Line]]

    Public Sub [Get](<Out> ByRef [Next] As Integer) ' [[function Desk.Get]]
    End Sub

    Public Sub Mark(amount As Long) ' [[function Desk.Mark]]
    End Sub

    Public Sub Mark(amount As Decimal) ' [[function Desk.Mark]]
    End Sub

    Public Sub Mark([with] As Tender) ' [[function Desk.Mark; uses Tender]]
    End Sub

    Public Sub Mark([End] As Char) ' [[function Desk.Mark]]
    End Sub

    Public Sub Run(note As String) ' [[function Desk.Run]]
        [Get](1) ' [[calls Desk.Get]]
        Me.Get(2) ' [[calls Desk.Get]]
        Mark(1L) ' [[calls Desk.Mark#1]]
        Mark(1.5D) ' [[calls Desk.Mark#2]]
        Mark(CDec(note)) ' [[calls Desk.Mark#2]]
        Mark(Tender.Card) ' [[calls Desk.Mark#3; uses Tender]]
        Mark("a"c) ' [[calls Desk.Mark#4]]
        Dim empty = New Receipt(3) {} ' [[uses Receipt]]
        Sold.Print(1).Send() ' [[calls Receipt.Print; calls Receipt.Send; uses Receipt]]
        Dim other As New Receipt() ' [[calls Receipt; uses Receipt]]
        note.Shout().Shout(2) ' [[calls Extras.Shout; calls Extras.Shout]]
        note.Shout(1, 2)
        String.Format("{0}", note)
        IO.File.Delete(note)
    End Sub

    Public Function Format(text As String) As String ' [[function Desk.Format]]
        Return text
    End Function

    Public Sub Delete(text As String) ' [[function Desk.Delete]]
    End Sub
End Class

Public Module Extras ' [[class Extras]]
    <Extension()>
    Public Function Shout(text As String, Optional times As Integer = 1) As String ' [[function Extras.Shout]]
        Return text
    End Function
End Module
