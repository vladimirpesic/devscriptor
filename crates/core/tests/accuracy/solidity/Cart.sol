// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

uint256 constant MAX_ITEMS = 10; // [[constant MAX_ITEMS]]

function computeTotal(uint256 count) pure returns (uint256) { // [[function computeTotal]]
    return count + MAX_ITEMS; // [[reads MAX_ITEMS]]
}

interface Payable { // [[interface Payable]]
    function pay() external returns (uint256); // [[function Payable.pay]]
}

contract Base { // [[class Base]]
    function describe() internal pure returns (string memory) { // [[function Base.describe]]
        return "base";
    }
}

contract Cart is Base, Payable { // [[class Cart; extends Base; implements Payable]]
    function checkout() public returns (string memory) { // [[function Cart.checkout]]
        validate(); // [[calls Cart.validate]]
        this.pay(); // [[calls Cart.pay]]
        return describe(); // [[calls Base.describe]]
    }

    function validate() public pure returns (bool) { // [[function Cart.validate]]
        return true;
    }

    function pay() external pure returns (uint256) { // [[function Cart.pay]]
        return 1;
    }
}
