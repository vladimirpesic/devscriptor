from cart import Cart
from order import Order


def told(it, other):  # [[function told]]
    if isinstance(it, Cart) and it.validate():  # [[calls Cart.validate]]
        it.validate()  # [[calls Cart.validate]]
    if isinstance(it, str):
        it = Order()  # [[calls Order]]
        it.validate()  # [[calls Order.validate]]
    match other:
        case Cart() as cart:
            cart.validate()  # [[calls Cart.validate]]
        case Order():
            other.validate()  # [[calls Order.validate]]
    return other.validate() if isinstance(other, Order) else False  # [[calls Order.validate]]
