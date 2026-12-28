def _label():  # [[function _label]]
    return "order"


class Order:  # [[class Order]]
    def checkout(self):  # [[function Order.checkout]]
        return self.validate()  # [[calls Order.validate]]

    def validate(self):  # [[function Order.validate]]
        return _label()  # [[calls _label@order]]

    def clear(self):  # [[function Order.clear]]
        return None

    def splitlines(self):  # [[function Order.splitlines]]
        return []
