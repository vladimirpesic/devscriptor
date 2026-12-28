export default function half(value: number): number { // [[function half]]
  return value / 2;
}

function twice(value: number): number { // [[function twice]]
  return value * 2;
}
export { twice as double };
