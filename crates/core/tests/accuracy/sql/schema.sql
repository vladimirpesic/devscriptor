CREATE TABLE customers ( -- [[table customers]]
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL
);

CREATE TABLE carts ( -- [[table carts; references customers]]
    id INTEGER PRIMARY KEY,
    customer_id INTEGER NOT NULL REFERENCES customers(id)
);

CREATE TABLE orders ( -- [[table orders; references carts; references customers]]
    id INTEGER PRIMARY KEY,
    cart_id INTEGER NOT NULL REFERENCES carts(id),
    customer_id INTEGER NOT NULL,
    FOREIGN KEY (customer_id) REFERENCES customers(id)
);

CREATE INDEX orders_by_cart ON orders (cart_id); -- [[index orders_by_cart]]
