// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Cart} from "./Cart.sol";
import {Order} from "./Order.sol";

contract Shelf { // [[class Shelf]]
    struct Slot { // [[struct Slot]]
        Order held;
    }

    Cart private current;
    Order[] private waiting;
    mapping(address => Order) private named;
    mapping(address => Slot) private slots;

    function pick() public view returns (Cart) { // [[function Shelf.pick]]
        return current;
    }

    function sweep(address who) external { // [[function Shelf.sweep]]
        current.validate(); // [[calls Cart.validate]]
        waiting[0].validate(); // [[calls Order.validate]]
        named[who].validate(); // [[calls Order.validate]]
        slots[who].held.validate(); // [[calls Order.validate]]
        Cart picked = pick(); // [[calls Shelf.pick]]
        picked.validate(); // [[calls Cart.validate]]
        pick().validate(); // [[calls Shelf.pick; calls Cart.validate]]
        Slot storage slot = slots[who];
        slot.held.validate(); // [[calls Order.validate]]
    }
}
