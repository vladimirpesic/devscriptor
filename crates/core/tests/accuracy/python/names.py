"""Which definition a name is of: by the scope it is written in and what the
file imports."""

import stock
from stock import Slip as Paper  # [[uses Slip@stock]]


class Slip:  # [[class Slip]]
    class Row:  # [[class Row]]
        pass

    def size(self) -> int:  # [[function Slip.size]]
        return 1

    def first(self) -> "Slip.Row":  # [[function Slip.first; uses Row@names]]
        return Slip.Row()  # [[uses Slip@names; calls Row@names]]


def paper(own: Slip, taken: Paper, far: stock.Slip) -> None:  # [[function paper; uses Slip@names; uses Slip@stock]]
    own.size()  # [[calls Slip.size@names]]
    taken.size()  # [[calls Slip.size@stock]]
    far.size()  # [[calls Slip.size@stock]]


def local() -> int:  # [[function local]]
    class Slip:  # [[class Slip]]
        pass

    made = Slip()  # [[calls Slip#2@names]]
    return 1


def helped() -> int:  # [[function helped]]
    def weigh() -> int:  # [[function weigh]]
        return 1

    return weigh()  # [[calls weigh@names]]


def unhelped() -> int:  # [[function unhelped]]
    return stock.weigh()  # [[calls weigh@stock]]
