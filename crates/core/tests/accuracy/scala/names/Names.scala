package names

import stock.{Slip => Paper}

// Which definition a name is of: by the class it is in and what is imported.
class Slip { // [[class Slip]]
  def size(): Int = 1 // [[function Slip.size]]
}

class Desk { // [[class Desk]]
  def own(slip: Slip): Int = { // [[function Desk.own; uses Slip@Names]]
    slip.size() // [[calls Slip.size@Names]]
  }

  def taken(slip: Paper): Int = { // [[function Desk.taken; uses Slip@Stock]]
    slip.size() // [[calls Slip.size@Stock]]
  }

  def generic[Slip](slip: Slip): Slip = slip // [[function Desk.generic]]
}
