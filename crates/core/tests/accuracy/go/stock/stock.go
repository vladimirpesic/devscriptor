package stock

// Slip is another package's.
type Slip struct{} // [[struct Slip]]

func (s Slip) Size() int { // [[function Slip.Size]]
	return 2
}

func Weigh() int { // [[function Weigh]]
	return 2
}
