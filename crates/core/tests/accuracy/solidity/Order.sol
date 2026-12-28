// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

contract Order { // [[class Order]]
    function checkout() public pure returns (bool) { // [[function Order.checkout]]
        return validate(); // [[calls Order.validate]]
    }

    function validate() public pure returns (bool) { // [[function Order.validate]]
        return true;
    }

    function push(uint256 item) public pure returns (uint256) { // [[function Order.push]]
        return item;
    }

    function encode(uint256 item) public pure returns (uint256) { // [[function Order.encode]]
        return item;
    }
}
