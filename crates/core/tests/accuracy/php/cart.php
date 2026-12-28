<?php

const MAX_ITEMS = 10; // [[constant MAX_ITEMS]]

function compute_total(int $count): int // [[function compute_total]]
{
    return min($count, MAX_ITEMS); // [[reads MAX_ITEMS]]
}

interface Payable // [[interface Payable]]
{
    public function pay(): int; // [[function Payable.pay]]
}

class Base // [[class Base]]
{
    protected function describe(): string // [[function Base.describe]]
    {
        return 'base';
    }
}

class Cart extends Base implements Payable // [[class Cart; extends Base; implements Payable]]
{
    public static function create(): Cart // [[function Cart.create]]
    {
        return new Cart(); // [[calls Cart]]
    }

    public function checkout(): string // [[function Cart.checkout]]
    {
        $this->validate(); // [[calls Cart.validate]]
        $this->pay(); // [[calls Cart.pay]]
        return $this->describe(); // [[calls Base.describe]]
    }

    public function validate(): bool // [[function Cart.validate]]
    {
        return true;
    }

    public function pay(): int // [[function Cart.pay]]
    {
        return 1;
    }
}
