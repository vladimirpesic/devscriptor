class Order { // [[class Order]]
  bool checkout() { // [[function Order.checkout]]
    return this.validate(); // [[calls Order.validate]]
  }

  bool validate() { // [[function Order.validate]]
    return true;
  }

  void clear() {} // [[function Order.clear]]

  String join(String separator) { // [[function Order.join]]
    return separator;
  }
}
