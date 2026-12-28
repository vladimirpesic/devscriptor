package main

const MaxItems = 10 // [[constant MaxItems]]

func computeTotal(count int) int { // [[function computeTotal]]
	return min(count, MaxItems) // [[reads MaxItems]]
}

type Payable interface { // [[interface Payable]]
	Pay() int // [[function Payable.Pay]]
}

type Base struct{} // [[struct Base]]

func (b *Base) Describe() string { // [[function Base.Describe]]
	return "base"
}

type Cart struct { // [[struct Cart]]
	Base
}

func NewCart() *Cart { // [[function NewCart]]
	return &Cart{}
}

func (c *Cart) Checkout() string { // [[function Cart.Checkout]]
	c.Validate()        // [[calls Cart.Validate]]
	return c.Describe() // [[calls Base.Describe]]
}

func (c *Cart) Validate() bool { // [[function Cart.Validate]]
	return true
}

func (c *Cart) Pay() int { // [[function Cart.Pay]]
	return 1
}
