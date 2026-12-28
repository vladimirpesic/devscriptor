import { Cart } from './cart.js';
import { Order } from './order.js';

export class Shelf { // [[class Shelf]]
  waiting = [new Order()]; // [[calls Order]]

  constructor() { // [[function Shelf.constructor]]
    this.current = new Cart(); // [[calls Cart]]
  }

  pick() { // [[function Shelf.pick]]
    return this.current;
  }

  /** @param {Order} last */
  sweep(last) { // [[function Shelf.sweep]]
    this.current.validate(); // [[calls Cart.validate]]
    this.waiting[0].validate(); // [[calls Order.validate]]
    for (const each of this.waiting) {
      each.validate(); // [[calls Order.validate]]
    }
    this.waiting.forEach((each) => each.validate()); // [[calls Order.validate]]
    const picked = this.pick(); // [[calls Shelf.pick]]
    picked.validate(); // [[calls Cart.validate]]
    this.pick().validate(); // [[calls Shelf.pick; calls Cart.validate]]
    last.validate(); // [[calls Order.validate]]
  }
}
