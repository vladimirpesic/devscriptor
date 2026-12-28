from dataclasses import dataclass, field
from typing import Optional

from cart import Cart
from order import Order


@dataclass
class Bin:  # [[class Bin]]
    current: Cart
    waiting: list[Order] = field(default_factory=list)


class Shelf:  # [[class Shelf]]
    def __init__(self, named: dict[str, Order], last: Optional[Order] = None):  # [[function Shelf.__init__]]
        self.current = Cart()  # [[calls Cart]]
        self.waiting = [Order()]  # [[calls Order]]
        self.named = named
        self.last = last

    def pick(self) -> Cart:  # [[function Shelf.pick]]
        return self.current

    def make(self):  # [[function Shelf.make]]
        return Order()  # [[calls Order]]

    def sweep(self, box: Bin):  # [[function Shelf.sweep]]
        self.current.validate()  # [[calls Cart.validate]]
        self.waiting[0].validate()  # [[calls Order.validate]]
        self.named["a"].validate()  # [[calls Order.validate]]
        self.last.validate()  # [[calls Order.validate]]
        for each in self.waiting:
            each.validate()  # [[calls Order.validate]]
        for name, each in self.named.items():
            each.validate()  # [[calls Order.validate]]
        [each.validate() for each in box.waiting]  # [[calls Order.validate]]
        picked = self.pick()  # [[calls Shelf.pick]]
        picked.validate()  # [[calls Cart.validate]]
        self.pick().validate()  # [[calls Shelf.pick; calls Cart.validate]]
        self.make().validate()  # [[calls Shelf.make; calls Order.validate]]
        box.current.validate()  # [[calls Cart.validate]]
        if (found := self.named.get("b")) is not None:
            found.validate()  # [[calls Order.validate]]
        if isinstance(box, Order):
            box.validate()  # [[calls Order.validate]]
