// Which definition a name is of: by the type it is in.
struct Slip { // [[struct Slip]]
    struct Row { // [[struct Row]]
        func size() -> Int { 1 } // [[function Row.size]]
    }

    enum Kind { case open, closed } // [[enum Kind]]

    func own(row: Row, kind: Kind) -> Int { // [[function Slip.own; uses Row; uses Kind]]
        return row.size() // [[calls Row.size]]
    }
}

struct Desk { // [[struct Desk]]
    struct Row { // [[struct Row]]
        func width() -> Int { 2 } // [[function Row.width]]
    }

    func own(row: Row) -> Int { // [[function Desk.own; uses Row#2]]
        return row.width() // [[calls Row.width]]
    }

    func taken(row: Slip.Row) -> Int { // [[function Desk.taken; uses Row#1]]
        return row.size() // [[calls Row.size]]
    }
}
