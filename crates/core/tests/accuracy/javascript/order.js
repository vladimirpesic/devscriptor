const label = () => 'order'; // [[function label]]

export class Order { // [[class Order]]
  checkout() { // [[function Order.checkout]]
    return this.validate(); // [[calls Order.validate]]
  }

  validate() { // [[function Order.validate]]
    return label(); // [[calls label@order]]
  }

  clear() { // [[function Order.clear]]
    return null;
  }

  join() { // [[function Order.join]]
    return '';
  }
}
