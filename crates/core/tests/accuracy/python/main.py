import json

from cart import MAX_ITEMS, Cart, compute_total


def loads(text):  # [[function loads]]
    return text


def run(path):  # [[function run]]
    compute_total(MAX_ITEMS)  # [[calls compute_total; reads MAX_ITEMS]]
    basket = Cart()  # [[calls Cart]]
    basket.checkout()  # [[calls Cart.checkout]]
    Cart.create().validate()  # [[calls Cart.create; calls Cart.validate]]
    names = [1, 2]
    names.clear()
    lines = (
        path.read_text(encoding="utf-8")
        .strip()
        .splitlines()
    )
    json.loads("1")
    loads("a")  # [[calls loads]]
    return lines
