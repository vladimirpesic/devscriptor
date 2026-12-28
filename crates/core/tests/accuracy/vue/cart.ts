export const MAX_ITEMS = 10; // [[constant MAX_ITEMS]]

export function computeTotal(count: number): number { // [[function computeTotal]]
  return Math.min(count, MAX_ITEMS); // [[reads MAX_ITEMS]]
}

export interface Payable { // [[interface Payable]]
  pay(): number; // [[function Payable.pay]]
}

export class Base { // [[class Base]]
  describe(): string { // [[function Base.describe]]
    return 'base';
  }
}

export class Cart extends Base implements Payable { // [[class Cart; extends Base; implements Payable]]
  static create(): Cart { // [[function Cart.create]]
    return new Cart(); // [[calls Cart]]
  }

  checkout(): string { // [[function Cart.checkout]]
    this.validate(); // [[calls Cart.validate]]
    this.pay(); // [[calls Cart.pay]]
    return this.describe(); // [[calls Base.describe]]
  }

  validate(): boolean { // [[function Cart.validate]]
    return true;
  }

  pay(): number { // [[function Cart.pay]]
    return 1;
  }
}
