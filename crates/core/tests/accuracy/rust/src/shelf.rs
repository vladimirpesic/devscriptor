use std::collections::HashMap;
use std::sync::Arc;

use crate::cart::Cart;
use crate::order::Order;

pub struct Shelf { // [[struct Shelf]]
    current: Arc<Cart>,
    waiting: Vec<Order>,
    named: HashMap<String, Order>,
    last: Option<Order>,
}

pub enum Found { // [[enum Found]]
    One(Order),
    Whole { it: Cart },
}

impl Shelf {
    fn pick(&self) -> Result<&Cart, String> { // [[function Shelf.pick]]
        Ok(&self.current)
    }

    fn sweep(&self, found: Found) -> Result<(), String> { // [[function Shelf.sweep]]
        self.current.validate(); // [[calls Cart.validate]]
        self.waiting[0].validate(); // [[calls Order.validate]]
        self.named["a"].validate(); // [[calls Order.validate]]
        for each in &self.waiting {
            each.validate(); // [[calls Order.validate]]
        }
        for (_, each) in self.named.iter() {
            each.validate(); // [[calls Order.validate]]
        }
        self.waiting.iter().for_each(|each| assert!(each.validate())); // [[calls Order.validate]]
        self.waiting.iter().any(|each| each.validate()); // [[calls Order.validate]]
        if let Some(sure) = &self.last {
            sure.validate(); // [[calls Order.validate]]
        }
        let Some(sure) = self.last.as_ref() else {
            return Ok(());
        };
        sure.validate(); // [[calls Order.validate]]
        let picked = self.pick()?; // [[calls Shelf.pick]]
        picked.validate(); // [[calls Cart.validate]]
        self.pick()?.validate(); // [[calls Shelf.pick; calls Cart.validate]]
        self.pick().unwrap().validate(); // [[calls Shelf.pick; calls Cart.validate]]
        match found {
            Found::One(inner) => inner.validate(), // [[calls Order.validate]]
            Found::Whole { it } => it.validate(), // [[calls Cart.validate]]
        };
        Ok(())
    }
}
