package main

type Order struct{} // [[struct Order]]

func (o *Order) Checkout() bool { // [[function Order.Checkout]]
	return o.Validate() // [[calls Order.Validate]]
}

func (o *Order) Validate() bool { // [[function Order.Validate]]
	return true
}

func (o *Order) Reset() {} // [[function Order.Reset]]

func (o *Order) String() string { // [[function Order.String]]
	return ""
}
