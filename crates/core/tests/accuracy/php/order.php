<?php

class Order // [[class Order]]
{
    public function checkout(): bool // [[function Order.checkout]]
    {
        return $this->validate(); // [[calls Order.validate]]
    }

    public function validate(): bool // [[function Order.validate]]
    {
        return true;
    }

    public function getTimestamp(): int // [[function Order.getTimestamp]]
    {
        return 0;
    }

    public function format(string $pattern): string // [[function Order.format]]
    {
        return $pattern;
    }
}
