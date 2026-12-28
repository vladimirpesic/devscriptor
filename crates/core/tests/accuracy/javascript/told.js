import { Cart } from './cart.js';
import { Order } from './order.js';

/**
 * Takes one of each.
 * @param {Array<Order>} all
 * @param {Cart} [first]
 * @returns {Order}
 */
export function told(all, first, it) { // [[function told]]
  all[0].validate(); // [[calls Order.validate]]
  first.validate(); // [[calls Cart.validate]]
  if (it instanceof Cart) {
    it.validate(); // [[calls Cart.validate]]
  }
  return all[0];
}

export function again(all) { // [[function again]]
  told(all).validate(); // [[calls told; calls Order.validate]]
}
