class Basket { // [[class Basket]]
  constructor(owner) { // [[function Basket.constructor]]
    this.owner = owner;
  }

  static of(owner) { // [[function Basket.of]]
    return new Basket(owner); // [[calls Basket]]
  }

  total() { // [[function Basket.total]]
    return this.owner.length;
  }
}

module.exports = Basket;
