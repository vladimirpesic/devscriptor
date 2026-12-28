package main

type Shelf struct { // [[struct Shelf]]
	current *Cart
	waiting []*Order
	named   map[string]*Order
}

func (s *Shelf) Pick() (*Cart, error) { // [[function Shelf.Pick]]
	return s.current, nil
}

func newShelf() *Shelf { // [[function newShelf]]
	return &Shelf{current: &Cart{}}
}

func (s *Shelf) Sweep(several ...*Order) { // [[function Shelf.Sweep]]
	s.current.Validate()    // [[calls Cart.Validate]]
	s.waiting[0].Validate() // [[calls Order.Validate]]
	s.named["a"].Validate() // [[calls Order.Validate]]
	for _, each := range s.waiting {
		each.Validate() // [[calls Order.Validate]]
	}
	for _, each := range several {
		each.Validate() // [[calls Order.Validate]]
	}
	if found, ok := s.named["b"]; ok {
		found.Validate() // [[calls Order.Validate]]
	}
	picked, _ := s.Pick() // [[calls Shelf.Pick]]
	picked.Validate()     // [[calls Cart.Validate]]
	other := newShelf()   // [[calls newShelf]]
	other.current.Validate() // [[calls Cart.Validate]]
	var any interface{} = s
	if sure, ok := any.(*Order); ok {
		sure.Validate() // [[calls Order.Validate]]
	}
	switch kind := any.(type) {
	case *Cart:
		kind.Validate() // [[calls Cart.Validate]]
	case *Order:
		kind.Validate() // [[calls Order.Validate]]
	}
}
