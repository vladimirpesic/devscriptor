mod cart;
mod order;
mod shelf;

use cart::{Cart, MAX_ITEMS, compute_total};
use std::fs;

fn read_to_string(name: &str) -> &str { // [[function read_to_string]]
    name
}

fn matches(name: &str) -> bool { // [[function matches]]
    name.is_empty()
}

fn main() { // [[function main]]
    compute_total(MAX_ITEMS); // [[calls compute_total; reads MAX_ITEMS]]
    let basket = Cart::create(); // [[calls Cart.create]]
    basket.checkout(); // [[calls Cart.checkout]]
    Cart::create().validate(); // [[calls Cart.create; calls Cart.validate]]
    let mut names = vec![1, 2];
    names.clear();
    let doubled = names
        .iter()
        .map(|name| name * 2)
        .collect::<Vec<i32>>();
    matches!(doubled.len(), 0);
    let _ = fs::read_to_string("a");
    read_to_string("a"); // [[calls read_to_string]]
    matches("a"); // [[calls matches]]
}
