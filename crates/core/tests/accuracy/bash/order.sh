#!/usr/bin/env bash
label() { # [[function label]]
  echo order
}

describe() { # [[function describe]]
  label # [[calls label@order]]
}
