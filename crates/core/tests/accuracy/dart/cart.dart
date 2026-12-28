const maxItems = 10; // [[constant maxItems]]

int computeTotal(int count) { // [[function computeTotal]]
  return count + maxItems; // [[reads maxItems]]
}

abstract class Payable { // [[class Payable]]
  int pay(); // [[function Payable.pay]]
}

class Base { // [[class Base]]
  String describe() { // [[function Base.describe]]
    return 'base';
  }
}

class Cart extends Base implements Payable { // [[class Cart; extends Base; implements Payable]]
  static Cart create() { // [[function Cart.create]]
    return Cart(); // [[calls Cart]]
  }

  String checkout() { // [[function Cart.checkout]]
    this.validate(); // [[calls Cart.validate]]
    pay(); // [[calls Cart.pay]]
    return this.describe(); // [[calls Base.describe]]
  }

  bool validate() { // [[function Cart.validate]]
    return true;
  }

  int pay() { // [[function Cart.pay]]
    return 1;
  }
}
