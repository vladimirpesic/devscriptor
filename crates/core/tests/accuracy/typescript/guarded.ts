import { counter, guard } from './guard';

export function guarded() { // [[function guarded]]
  const check = guard(3); // [[calls guard#1]]
  tally(2);
  return check(counter().tally(1)); // [[calls counter; calls tally]]
}
