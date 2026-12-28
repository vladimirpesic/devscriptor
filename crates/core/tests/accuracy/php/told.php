<?php

/**
 * @property-read Cart $first
 * @method Order last()
 */
class Told // [[class Told]]
{
    /**
     * @param array<int, Order> $all
     * @return Order[]
     */
    public function sort(array $all, mixed $it): array // [[function Told.sort]]
    {
        $all[0]->validate(); // [[calls Order.validate]]
        if ($it instanceof Cart) {
            $it->validate(); // [[calls Cart.validate]]
        }
        /** @var Order $found */
        $found = find($it);
        $found->validate(); // [[calls Order.validate]]
        $this->first->validate(); // [[calls Cart.validate]]
        $this->last()->validate(); // [[calls Order.validate]]
        foreach ($this->sort($all, null) as $each) {
            $each->validate(); // [[calls Order.validate]]
        }
        return $all;
    }
}
