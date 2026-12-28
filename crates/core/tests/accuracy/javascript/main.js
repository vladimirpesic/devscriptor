import * as path from 'node:path';
import { Cart, MAX_ITEMS, computeTotal } from './cart.js';

function resolve(name) { // [[function resolve]]
  return name;
}

export function run() { // [[function run]]
  computeTotal(MAX_ITEMS); // [[calls computeTotal; reads MAX_ITEMS]]
  const basket = new Cart(); // [[calls Cart]]
  basket.checkout(); // [[calls Cart.checkout]]
  Cart.create().validate(); // [[calls Cart.create; calls Cart.validate]]
  const names = new Map();
  names.clear();
  [...names.keys()]
    .map((name) => name.trim())
    .filter((name) => name.length > 1)
    .join(',');
  path.resolve('a');
  resolve('a'); // [[calls resolve]]
}
