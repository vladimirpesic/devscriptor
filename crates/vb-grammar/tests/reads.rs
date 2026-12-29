//! The grammar reads Visual Basic .NET without an error, and gives what it
//! reads the shape its callers look for.

use tree_sitter::{Node, Parser, Tree};

fn parse(source: &str) -> Tree {
    let mut parser = Parser::new();
    parser
        .set_language(&devscriptor_vb_grammar::LANGUAGE.into())
        .expect("a language this tree-sitter reads");
    parser.parse(source, None).expect("a tree")
}

/// The first node that was not read, with its line.
fn unread(node: Node) -> Option<(usize, String)> {
    if node.is_error() || node.is_missing() {
        return Some((node.start_position().row + 1, node.to_sexp()));
    }
    let mut cursor = node.walk();
    node.children(&mut cursor).find_map(unread)
}

/// Every node of `kind` in `node`, as its text.
fn texts<'a>(node: Node, kind: &str, source: &'a str) -> Vec<&'a str> {
    let mut found = Vec::new();
    if node.kind() == kind {
        found.push(&source[node.byte_range()]);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        found.extend(texts(child, kind, source));
    }
    found
}

const TYPES: &str = "\
Option Strict On
Imports System.Collections.Generic, Txt = System.Text
Imports <xmlns:shop=\"urn:shop\">

<Assembly: CLSCompliant(True)>

Namespace Global.Shop
    ''' <summary>A cart.</summary>
    <Serializable, DebuggerDisplay(\"{Total}\")>
    Partial Public MustInherit Class Cart(Of T As {Class, New}, TKey)
        Inherits Basket(Of T)
        Implements IDisposable, IEnumerable(Of T)

        <ThreadStatic> Private Shared _count, _last As Integer, name$ = \"cart\"
        Private ReadOnly _lines As New List(Of Line) From {New Line(1), New Line(2)}
        Private ReadOnly _sizes()() As Integer = New Integer(2)() {}
        Private Const Limit As Decimal = 1.5D, [End] As String = \"end\"
        Private WithEvents _timer As Timers.Timer

        Public Event Changed As EventHandler(Of ChangedEventArgs)
        Public Event Sold(ByVal sender As Object, e As EventArgs)
        Public Custom Event Opened As EventHandler
            AddHandler(value As EventHandler)
                _opened = CType([Delegate].Combine(_opened, value), EventHandler)
            End AddHandler
            RemoveHandler(value As EventHandler)
            End RemoveHandler
            RaiseEvent(sender As Object, e As EventArgs)
            End RaiseEvent
        End Event

        Public Property Name As String = \"none\"
        Public Overridable ReadOnly Property Items As New List(Of T)
        Default Public Property Item(index As Integer) As T Implements IList(Of T).Item
            Get
                Return _lines(index)
            End Get
            Private Set(value As T)
                _lines(index) = value
            End Set
        End Property

        Shared Sub New()
        End Sub

        Public Sub New(ByVal first As T, Optional ByRef size As Integer = 0, ParamArray rest() As T)
            MyBase.New(first)
        End Sub

        Public MustOverride Function Total(Of U As Structure)(<Out> ByRef found As U?) As Decimal
        Friend Async Function LoadAsync() As Task(Of T) Implements ILoader.Load, ILoader2.Load
            Return Await _loader.LoadAsync().ConfigureAwait(False)
        End Function
        Private Declare Auto Function GetTickCount Lib \"kernel32\" Alias \"GetTickCount64\" () As Long
        Public Shared Operator +(a As Cart(Of T, TKey), b As Cart(Of T, TKey)) As Integer
            Return 1
        End Operator
        Public Shared Widening Operator CType(value As Integer) As Cart(Of T, TKey)
            Return Nothing
        End Operator

        Private Enum State As Byte
            Open = 1
            [Closed]
            <Obsolete> Lost = Open Or Closed
        End Enum
        Protected Structure Line
            Public At As Integer
        End Structure
        Interface ILoader
            Inherits IDisposable
            ReadOnly Property Ready As Boolean
            Function Load() As T
            Sub Clear()
        End Interface
        Delegate Function Chooser(Of In A, Out R)(value As A) As R
    End Class
End Namespace

Module Helpers
    <System.Runtime.CompilerServices.Extension()>
    Public Function Twice(value As Integer) As Integer
        Return value * 2
    End Function
End Module
";

const STATEMENTS: &str = "\
Class Till
    Sub Work(args As String())
        Dim a, b As Integer, c = 1, d() As String = {\"x\", \"y\"}
        Dim who = New With {.Name = \"a\", Key .Age = 3}
        Dim text = $\"{who.Name,-10} is {who.Age:000} and {{not}} {If(a > 1, \"old\", \"new\")}\"
        Dim dated = #12/31/2025 11:59:59 PM#, letter = \"a\"c, big = &HFF_FFUL, one = 1.5E+3R
        If a = 1 AndAlso Not b <> 2 Then Work(Nothing) Else b += 1 : c -= 1
        If TypeOf who Is Cart OrElse a Mod 2 = 0 Then
            a = b ^ 2 \\ 3 << 1
        ElseIf (b Xor c) = 0 Then
            b = -a
        Else
            c = CInt(\"1\") + CType(args(0), Integer)
        End If
        Select Case a
            Case 1, 2 To 5, Is >= 10 : Work(args)
            Case Else
                Exit Select
        End Select
        For i As Integer = 0 To 10 Step 2
            If i = 4 Then Continue For
        Next i
        For Each line As String In args.Where(Function(it) it.Length > 1).ToArray()
            Console.WriteLine(line)
        Next
        While a > 0
            a -= 1
        End While
        Do While b > 0
            b -= 1
        Loop
        Do
            c += 1
        Loop Until c = 10
        Using file = IO.File.OpenText(\"a\"), other As New IO.MemoryStream()
        End Using
        SyncLock Me
        End SyncLock
        With who
            .Name = \"b\"
            .Friends(0).Name = .Name & \"c\"
        End With
        Try
            Throw New ArgumentException(NameOf(args), innerException:=Nothing)
        Catch e As IOException When e.HResult = 1
            Throw
        Catch
        Finally
            Erase d
        End Try
        AddHandler Changed, AddressOf OnChanged
        AddHandler Changed, Sub(sender, e) Work(args)
        RemoveHandler Changed, AddressOf OnChanged
        RaiseEvent Changed(Me, EventArgs.Empty)
        ReDim Preserve d(10), args(a)
        On Error Resume Next
        GoTo done
done:   Dim run = Async Function()
                      Await Task.Delay(1)
                      Return 1
                  End Function
        Dim found = From it In args, other In d
                    Where it.Length > 1 AndAlso
                          other IsNot Nothing
                    Order By it.Length Descending, it
                    Join third In args On it Equals third
                    Group By it.Length Into parts = Group, Count()
                    Let half = Length \\ 2
                    Select New With {half, .All = parts}
        Dim page = <cart id=<%= a %> size=\"2\">
                       <!-- lines -->
                       <%= From it In args Select <line><%= it %></line> %>
                       <empty/>
                   </cart>
        Dim ids = page.<line>.@id, all = page...<line>
        Dim long_call = Work2(a, _
                              b)?.Length, chained = args _
            .First() _
            .Trim()
        Work2(a, , b) : [Stop]()
        group = join.where(from, [select])
        x!Name = who?.Name
        Mid(text, 1, 2) = \"ab\"
        Call Work(args)
        Stop
        End
    End Sub
End Class
";

#[test]
fn types_and_their_members_are_read() {
    let tree = parse(TYPES);
    assert_eq!(unread(tree.root_node()), None);
    let names = |kind: &str| -> Vec<&str> {
        texts(tree.root_node(), kind, TYPES)
            .into_iter()
            .map(|text| text.lines().next().unwrap_or_default().trim())
            .collect()
    };
    assert_eq!(names("enum_block"), ["Private Enum State As Byte"]);
    assert_eq!(names("structure_block"), ["Protected Structure Line"]);
    assert_eq!(names("interface_block"), ["Interface ILoader"]);
    assert_eq!(names("module_block"), ["Module Helpers"]);
    assert_eq!(names("enum_member").len(), 3);
    // Two with a body, one without, two of an interface, one of a library's and
    // the module's.
    assert_eq!(names("constructor_declaration").len(), 2);
}

#[test]
fn statements_and_values_are_read() {
    let tree = parse(STATEMENTS);
    assert_eq!(unread(tree.root_node()), None);
}

/// A definition ends where it does, before the blank lines and the comments
/// after it.
#[test]
fn a_member_ends_on_its_last_line() {
    let source =
        "Class A\n    Sub B()\n    End Sub\n\n    ' next\n    Sub C()\n    End Sub\nEnd Class\n";
    let tree = parse(source);
    assert_eq!(
        texts(tree.root_node(), "method_declaration", source),
        ["Sub B()\n    End Sub", "Sub C()\n    End Sub"]
    );
}

/// What is not Visual Basic leaves the declarations around it as they are.
#[test]
fn an_error_stays_where_it_is() {
    let source = "Class A\n    Sub B()\n        x = = 1 )\n    End Sub\n    Sub C()\n    End Sub\nEnd Class\n";
    let tree = parse(source);
    assert!(unread(tree.root_node()).is_some());
    assert_eq!(
        texts(tree.root_node(), "method_declaration", source).len(),
        2
    );
    assert_eq!(texts(tree.root_node(), "class_block", source).len(), 1);
}

/// Each XML literal without an end is looked for to the end of the file, which
/// a file of nothing else does not take a time quadratic in its length for.
#[test]
fn many_literals_without_an_end_are_given_up_on() {
    let time = |literals: usize| {
        let source = format!(
            "Class A\nSub B()\n{}End Sub\nEnd Class\n",
            "x = <a>\n".repeat(literals)
        );
        let started = std::time::Instant::now();
        parse(&source);
        started.elapsed()
    };
    let (few, many) = (time(2_000), time(16_000));
    assert!(many < few * 32, "{few:?} for 2,000 and {many:?} for 16,000");
    // One that has an end is read still, in the next file.
    let source = "Class A\nSub B()\nDim x = <a>b</a>\nEnd Sub\nEnd Class\n";
    assert_eq!(unread(parse(source).root_node()), None);
}
