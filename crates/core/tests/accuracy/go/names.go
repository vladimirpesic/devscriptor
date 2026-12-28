package main

import (
	"errors"

	"example.com/shop/stock"
)

type Slip struct { // [[struct Slip]]
	next *Slip
}

func (s Slip) Size() int { // [[function Slip.Size; uses Slip@names]]
	return 1
}

func Weigh() int { // [[function Weigh]]
	return 1
}

func own(slip Slip) int { // [[function own; uses Slip@names]]
	Weigh()            // [[calls Weigh@names]]
	return slip.Size() // [[calls Slip.Size@names]]
}

func taken(slip stock.Slip, more map[string]*stock.Slip) error { // [[function taken; uses Slip@stock]]
	stock.Weigh() // [[calls Weigh@stock]]
	slip.Size()   // [[calls Slip.Size@stock]]
	return errors.New("none")
}
