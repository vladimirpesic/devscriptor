// Which definition a name is of: by what is imported, and under which name.
import 'stock.dart' as stock;

class Slip { // [[class Slip]]
  int size() => 1; // [[function Slip.size]]
}

int own(Slip slip) { // [[function own; uses Slip@names]]
  return slip.size(); // [[calls Slip.size@names]]
}

int taken(stock.Slip slip) { // [[function taken; uses Slip@stock]]
  return slip.size(); // [[calls Slip.size@stock]]
}

T generic<T extends Slip>(T slip) => slip; // [[function generic; uses Slip@names]]
