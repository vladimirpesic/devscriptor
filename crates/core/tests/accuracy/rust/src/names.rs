//! Which definition a name is of: by the module it is in and what is used.

use crate::stock;
use crate::stock::Slip as Paper;

pub struct Slip; // [[struct Slip]]

impl Slip {
    pub fn size(&self) -> u8 { // [[function Slip.size]]
        1
    }
}

pub trait Sink { // [[interface Sink]]
    type Error; // [[type_alias Error]]

    fn take(&self) -> Result<(), Self::Error>; // [[function Sink.take; uses Error@names]]
}

pub fn own(slip: &Slip) -> u8 { // [[function own; uses Slip@names]]
    slip.size() // [[calls Slip.size@names]]
}

pub fn taken(slip: &Paper, far: stock::Slip) -> u8 { // [[function taken; uses Slip@stock]]
    far.size(); // [[calls Slip.size@stock]]
    slip.size() // [[calls Slip.size@stock]]
}

pub fn told<S: Sink>(sink: S) -> Result<(), S::Error> { // [[function told; uses Sink; uses Error@names]]
    sink.take() // [[calls Sink.take]]
}
