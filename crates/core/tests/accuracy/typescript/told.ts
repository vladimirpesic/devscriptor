import { Cart } from './cart';
import { Order } from './order';

export function told(it: Cart | Order, all: { first: Cart; last?: Order }): boolean { // [[function told]]
  if (it instanceof Cart && it.validate()) { // [[calls Cart.validate]]
    return it.validate(); // [[calls Cart.validate]]
  }
  if (it instanceof Order) {
    return it.validate(); // [[calls Order.validate]]
  }
  all.first.validate(); // [[calls Cart.validate]]
  return all.last?.validate() ?? false; // [[calls Order.validate]]
}
