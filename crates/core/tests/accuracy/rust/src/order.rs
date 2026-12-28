fn label() -> &'static str { // [[function label]]
    "order"
}

pub struct Order; // [[struct Order]]

impl Order {
    pub fn checkout(&self) -> bool { // [[function Order.checkout]]
        label(); // [[calls label@order]]
        self.validate() // [[calls Order.validate]]
    }

    pub fn validate(&self) -> bool { // [[function Order.validate]]
        true
    }

    pub fn clear(&self) {} // [[function Order.clear]]

    pub fn collect(&self) -> u32 { // [[function Order.collect]]
        3
    }
}
