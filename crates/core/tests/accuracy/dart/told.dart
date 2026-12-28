import 'cart.dart';
import 'order.dart';

bool told(Object it, List<Order> all) { // [[function told]]
  if (it is Cart && it.validate()) { // [[calls Cart.validate]]
    return it.validate(); // [[calls Cart.validate]]
  }
  if (it is Order) {
    it.validate(); // [[calls Order.validate]]
  }
  return all.any((each) => each.validate() && each.validate()); // [[calls Order.validate]]
}
