pub const MAX_ITEMS: u32 = 10; // [[constant MAX_ITEMS]]

pub fn compute_total(count: u32) -> u32 { // [[function compute_total]]
    count.min(MAX_ITEMS) // [[reads MAX_ITEMS]]
}

fn label() -> &'static str { // [[function label]]
    "cart"
}

pub trait Payable { // [[interface Payable]]
    fn pay(&self) -> u32; // [[function Payable.pay]]
}

pub struct Cart; // [[struct Cart]]

impl Cart {
    pub fn create() -> Self { // [[function Cart.create]]
        Cart
    }

    pub fn checkout(&self) -> u32 { // [[function Cart.checkout]]
        label(); // [[calls label@cart]]
        self.validate(); // [[calls Cart.validate]]
        self.pay() // [[calls Cart.pay]]
    }

    pub fn validate(&self) -> bool { // [[function Cart.validate]]
        true
    }
}

impl Payable for Cart { // [[implements Payable from Cart]]
    fn pay(&self) -> u32 { // [[function Cart.pay]]
        1
    }
}
