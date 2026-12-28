package main

import (
	"bytes"
	"path/filepath"
)

func Join(name string) string { // [[function Join]]
	return name
}

func run(given *Cart, payable Payable) { // [[function run]]
	computeTotal(MaxItems) // [[calls computeTotal; reads MaxItems]]
	basket := &Cart{}
	basket.Checkout()    // [[calls Cart.Checkout]]
	given.Validate()     // [[calls Cart.Validate]]
	NewCart().Validate() // [[calls NewCart; calls Cart.Validate]]
	payable.Pay()        // [[calls Payable.Pay]]
	names := new(bytes.Buffer)
	names.Reset()
	_ = bytes.
		NewBufferString("a").
		String()
	filepath.Join("a")
	Join("a") // [[calls Join]]
}
