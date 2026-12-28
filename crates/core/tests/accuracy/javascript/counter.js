const Cart = require('./basket');
const rounded = require('./round');
const { up } = require('./round');

function count(owner) { // [[function count]]
  const cart = new Cart(owner); // [[calls Basket]]
  Cart.of(owner); // [[calls Basket.of]]
  up(1); // [[calls up]]
  rounded.up(2); // [[calls up]]
  return rounded(cart.total()); // [[calls half; calls Basket.total]]
}

module.exports = { count };
