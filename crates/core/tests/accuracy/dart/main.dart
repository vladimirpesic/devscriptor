import 'dart:convert' as convert;

import 'cart.dart';

String jsonDecode(String name) { // [[function jsonDecode]]
  return name;
}

void run(Cart? given, Payable payable) { // [[function run]]
  computeTotal(maxItems); // [[calls computeTotal; reads maxItems]]
  final basket = Cart(); // [[calls Cart]]
  basket.checkout(); // [[calls Cart.checkout]]
  given?.validate(); // [[calls Cart.validate]]
  Cart.create().validate(); // [[calls Cart.create; calls Cart.validate]]
  payable.pay(); // [[calls Payable.pay]]
  basket..checkout(); // [[calls Cart.checkout]]
  final names = ['a'];
  names.clear();
  names..clear();
  names
      .map((name) => name.trim())
      .where((name) => name.length > 1)
      .join(',');
  convert.jsonDecode('1');
  jsonDecode('a'); // [[calls jsonDecode]]
}
