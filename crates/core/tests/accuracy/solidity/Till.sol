// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import "./Cart.sol";
import "./Order.sol";

contract Till { // [[class Till]]
    function take(Order order) internal {} // [[function Till.take]]

    function take(Base base) internal {} // [[function Till.take]]

    function take(string memory name) internal {} // [[function Till.take]]

    function take(uint256 count) internal {} // [[function Till.take]]

    function open(Cart cart, Order order, string memory note, uint256 count) internal { // [[function Till.open]]
        take(order); // [[calls Till.take#1]]
        take(cart); // [[calls Till.take#2]]
        take(note); // [[calls Till.take#3]]
        take("now"); // [[calls Till.take#3]]
        take(count); // [[calls Till.take#4]]
        take(3); // [[calls Till.take#4]]
    }
}
