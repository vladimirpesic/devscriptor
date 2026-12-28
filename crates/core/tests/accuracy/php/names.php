<?php
// Which definition a name is of: by the namespace the code is in and what
// `use` takes from another.
namespace Shop\Names;

use Shop\Stock\Slip as Paper;
use Shop\Stock;
use function Shop\Stock\weigh;

class Slip // [[class Slip]]
{
    public function size(): int // [[function Slip.size]]
    {
        return 1;
    }

    public static function blank(): self // [[function Slip.blank]]
    {
        return new self(); // [[calls Slip@names]]
    }
}

function weigh_all(): int // [[function weigh_all]]
{
    return 0;
}

class Desk // [[class Desk]]
{
    public function open(Slip $own, Paper $taken, Stock\Slip $far, \Slip $none): void // [[function Desk.open; uses Slip@names; uses Slip@stock]]
    {
        $own->size(); // [[calls Slip.size@names]]
        $taken->size(); // [[calls Slip.size@stock]]
        $far->size(); // [[calls Slip.size@stock]]
        $none->size();
        weigh($taken); // [[calls weigh@stock]]
        weigh_all(); // [[calls weigh_all]]
        \weigh_all();
        Stock\weigh_all(); // [[calls weigh_all@stock]]
        $made = new Stock\Slip(); // [[calls Slip@stock]]
        $made->size(); // [[calls Slip.size@stock]]
        $weigh = fn () => 1;
        $weigh();
    }
}
