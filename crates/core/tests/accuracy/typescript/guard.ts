export function guard(limit: number) { // [[function guard]]
  return function guard(value: number) { // [[function guard]]
    return value < limit;
  };
}

export function counter() { // [[function counter]]
  function tally(value: number) { // [[function tally]]
    return value + 1;
  }
  return { tally }; // [[reads tally]]
}
