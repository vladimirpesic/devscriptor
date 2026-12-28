MAX_ITEMS = 10  # [[constant MAX_ITEMS]]


def compute_total(count):  # [[function compute_total]]
    return min(count, MAX_ITEMS)  # [[reads MAX_ITEMS]]


def _label():  # [[function _label]]
    return "cart"


class Base:  # [[class Base]]
    def describe(self):  # [[function Base.describe]]
        return _label()  # [[calls _label@cart]]


class Cart(Base):  # [[class Cart; extends Base]]
    @staticmethod
    def create():  # [[function Cart.create]]
        return Cart()  # [[calls Cart]]

    def checkout(self):  # [[function Cart.checkout]]
        self.validate()  # [[calls Cart.validate]]
        return self.describe()  # [[calls Base.describe]]

    def validate(self):  # [[function Cart.validate]]
        return True
