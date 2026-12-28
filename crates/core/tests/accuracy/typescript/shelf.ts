import { Cart } from './cart';
import { Order } from './order';

export class Shelf { // [[class Shelf]]
  private current = new Cart(); // [[calls Cart]]
  private waiting: Order[] = [];
  private named = new Map<string, Order>();
  private last?: Order;

  constructor(private readonly given: Cart) {} // [[function Shelf.constructor]]

  pick(): Cart { // [[function Shelf.pick]]
    return this.current;
  }

  async fetch(): Promise<Order> { // [[function Shelf.fetch]]
    return this.waiting[0];
  }

  async sweep({ inner }: { inner: Order }, ...several: Order[]): Promise<void> { // [[function Shelf.sweep]]
    this.current.validate(); // [[calls Cart.validate]]
    this.given.validate(); // [[calls Cart.validate]]
    this.waiting[0].validate(); // [[calls Order.validate]]
    this.named.get('a')!.validate(); // [[calls Order.validate]]
    this.last?.validate(); // [[calls Order.validate]]
    inner.validate(); // [[calls Order.validate]]
    for (const each of this.waiting) {
      each.validate(); // [[calls Order.validate]]
    }
    several.forEach((each) => each.validate()); // [[calls Order.validate]]
    this.waiting.map((each) => { each.validate(); }); // [[calls Order.validate]]
    const picked = this.pick(); // [[calls Shelf.pick]]
    picked.validate(); // [[calls Cart.validate]]
    const fetched = await this.fetch(); // [[calls Shelf.fetch]]
    fetched.validate(); // [[calls Order.validate]]
    (await this.fetch()).validate(); // [[calls Shelf.fetch; calls Order.validate]]
    const found = this.waiting.find((each) => each.validate()); // [[calls Order.validate]]
    found?.validate(); // [[calls Order.validate]]
  }
}
