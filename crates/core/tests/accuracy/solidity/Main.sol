// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Cart, MAX_ITEMS, Payable, computeTotal} from "./Cart.sol";

contract Main { // [[class Main]]
    uint256[] private names;

    function run(Cart given, Payable payment) external { // [[function Main.run]]
        computeTotal(MAX_ITEMS); // [[calls computeTotal; reads MAX_ITEMS]]
        Cart basket = new Cart(); // [[calls Cart]]
        basket.checkout(); // [[calls Cart.checkout]]
        given.validate(); // [[calls Cart.validate]]
        Payable(address(given)).pay(); // [[calls Payable; calls Payable.pay]]
        payment.pay(); // [[calls Payable.pay]]
        names.push(1);
        abi.encode(1);
    }
}
