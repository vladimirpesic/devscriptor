export const MAX_ITEMS = 10; // [[constant MAX_ITEMS]]

export function computeTotal(count) { // [[function computeTotal]]
  return Math.min(count, MAX_ITEMS); // [[reads MAX_ITEMS]]
}

function label() { // [[function label]]
  return 'cart';
}

export class Base { // [[class Base]]
  describe() { // [[function Base.describe]]
    return label(); // [[calls label@cart]]
  }
}

export class Cart extends Base { // [[class Cart; extends Base]]
  static create() { // [[function Cart.create]]
    return new Cart(); // [[calls Cart]]
  }

  checkout() { // [[function Cart.checkout]]
    this.validate(); // [[calls Cart.validate]]
    return this.describe(); // [[calls Base.describe]]
  }

  validate() { // [[function Cart.validate]]
    return true;
  }
}
