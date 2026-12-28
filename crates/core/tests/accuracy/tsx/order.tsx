export class Order { // [[class Order]]
  checkout(): boolean { // [[function Order.checkout]]
    return this.validate(); // [[calls Order.validate]]
  }

  validate(): boolean { // [[function Order.validate]]
    return true;
  }

  clear(): void {} // [[function Order.clear]]

  join(): string { // [[function Order.join]]
    return '';
  }
}
