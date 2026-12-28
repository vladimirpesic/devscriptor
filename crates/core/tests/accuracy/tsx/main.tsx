import * as path from 'node:path';
import { Cart, MAX_ITEMS, computeTotal } from './cart';

function resolve(name: string): string { // [[function resolve]]
  return name;
}

export function run(given: Cart): void { // [[function run]]
  computeTotal(MAX_ITEMS); // [[calls computeTotal; reads MAX_ITEMS]]
  const basket = new Cart(); // [[calls Cart]]
  basket.checkout(); // [[calls Cart.checkout]]
  given.validate(); // [[calls Cart.validate]]
  Cart.create().validate(); // [[calls Cart.create; calls Cart.validate]]
  const names = new Map<string, number>();
  names.clear();
  [...names.keys()]
    .map((name) => name.trim())
    .filter((name) => name.length > 1)
    .join(',');
  path.resolve('a');
  resolve('a'); // [[calls resolve]]
}

export function Badge(): JSX.Element { // [[function Badge]]
  return <span>1</span>;
}

export function Page(): JSX.Element { // [[function Page]]
  return <Badge />; // [[calls Badge]]
}
