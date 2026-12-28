package names

import stock.Slip as Paper

// Which definition a name is of: by the class it is in and what is imported.
class Slip { // [[class Slip]]
    fun size(): Int = 1 // [[function Slip.size]]
}

class Desk { // [[class Desk]]
    enum class Kind { OPEN, CLOSED } // [[enum Kind]]

    fun own(slip: Slip, kind: Kind): Int { // [[function Desk.own; uses Slip@Names; uses Kind]]
        return slip.size() // [[calls Slip.size@Names]]
    }

    fun taken(slip: Paper): Int { // [[function Desk.taken; uses Slip@Stock]]
        return slip.size() // [[calls Slip.size@Stock]]
    }

    fun <Slip> generic(slip: Slip): Slip = slip // [[function Desk.generic]]
}
