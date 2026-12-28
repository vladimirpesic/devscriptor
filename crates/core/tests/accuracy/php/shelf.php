<?php

class Shelf // [[class Shelf]]
{
    private Cart $current;

    /** @var Order[] */
    private array $waiting = [];

    public function __construct(private readonly Order $last) // [[function Shelf.__construct]]
    {
        $this->current = new Cart(); // [[calls Cart]]
    }

    public function pick(): Cart // [[function Shelf.pick]]
    {
        return $this->current;
    }

    public function sweep(Order ...$several): void // [[function Shelf.sweep]]
    {
        $this->current->validate(); // [[calls Cart.validate]]
        $this->last->validate(); // [[calls Order.validate]]
        $this->waiting[0]->validate(); // [[calls Order.validate]]
        foreach ($this->waiting as $each) {
            $each->validate(); // [[calls Order.validate]]
        }
        foreach ($several as $key => $each) {
            $each->validate(); // [[calls Order.validate]]
        }
        $picked = $this->pick(); // [[calls Shelf.pick]]
        $picked->validate(); // [[calls Cart.validate]]
        $this->pick()->validate(); // [[calls Shelf.pick; calls Cart.validate]]
        array_map(fn (Order $each) => $each->validate(), $several); // [[calls Order.validate]]
    }
}
