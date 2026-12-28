<?php
namespace Shop\Stock;

class Slip // [[class Slip]]
{
    public function size(): int // [[function Slip.size]]
    {
        return 2;
    }
}

function weigh(Slip $slip): int // [[function weigh]]
{
    return $slip->size(); // [[calls Slip.size@stock]]
}

function weigh_all(): int // [[function weigh_all]]
{
    return 1;
}
