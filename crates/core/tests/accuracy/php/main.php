<?php

require_once 'cart.php';

function load(string $name): string // [[function load]]
{
    return $name;
}

function run(?Cart $given, Payable $payable): void // [[function run]]
{
    compute_total(MAX_ITEMS); // [[calls compute_total; reads MAX_ITEMS]]
    $basket = new Cart(); // [[calls Cart]]
    $basket->checkout(); // [[calls Cart.checkout]]
    $given?->validate(); // [[calls Cart.validate]]
    Cart::create()->validate(); // [[calls Cart.create; calls Cart.validate]]
    $payable->pay(); // [[calls Payable.pay]]
    $now = new DateTimeImmutable('now');
    $now->getTimestamp();
    $now
        ->modify('+1 day')
        ->setTimezone(new DateTimeZone('UTC'))
        ->format('Y-m-d');
    $document = new DOMDocument();
    $document->load('a');
    load('a'); // [[calls load]]
}
