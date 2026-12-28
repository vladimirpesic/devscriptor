import rounded from './halved';
import { double, double as again } from './halved';

export function halves(value: number): number { // [[function halves]]
  double(value); // [[calls twice]]
  again(value); // [[calls twice]]
  return rounded(value); // [[calls half]]
}
