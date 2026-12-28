import 'cart.dart';
import 'order.dart';

class Shelf { // [[class Shelf]]
  final Cart current;
  final List<Order> waiting = [];
  final Map<String, Order> named = {};
  Order? last;

  Shelf(this.current); // [[function Shelf.Shelf]]

  Cart pick() => current; // [[function Shelf.pick]]

  Future<Order> fetch() async { // [[function Shelf.fetch]]
    return waiting[0];
  }

  Future<void> sweep(List<Order> several) async { // [[function Shelf.sweep]]
    current.validate(); // [[calls Cart.validate]]
    this.current.validate(); // [[calls Cart.validate]]
    waiting[0].validate(); // [[calls Order.validate]]
    waiting.first.validate(); // [[calls Order.validate]]
    named['a']?.validate(); // [[calls Order.validate]]
    last!.validate(); // [[calls Order.validate]]
    for (final each in waiting) {
      each.validate(); // [[calls Order.validate]]
    }
    for (Order each in several) {
      each.validate(); // [[calls Order.validate]]
    }
    waiting.forEach((each) => each.validate()); // [[calls Order.validate]]
    final picked = pick(); // [[calls Shelf.pick]]
    picked.validate(); // [[calls Cart.validate]]
    pick().validate(); // [[calls Shelf.pick; calls Cart.validate]]
    final fetched = await fetch(); // [[calls Shelf.fetch]]
    fetched.validate(); // [[calls Order.validate]]
  }
}
