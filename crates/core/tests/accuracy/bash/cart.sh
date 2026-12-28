#!/usr/bin/env bash
readonly MAX_ITEMS=10 # [[constant MAX_ITEMS]]

compute_total() { # [[function compute_total]]
  echo $(($1 + MAX_ITEMS)) # [[reads MAX_ITEMS]]
}

label() { # [[function label]]
  echo cart
}

checkout() { # [[function checkout]]
  label # [[calls label@cart]]
}
