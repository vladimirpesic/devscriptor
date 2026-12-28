#!/usr/bin/env bash
source ./cart.sh

run() { # [[function run]]
  local total
  total=$(compute_total "$MAX_ITEMS") # [[calls compute_total; reads MAX_ITEMS]]
  echo "describe $total"
  checkout | sort # [[calls checkout]]
}
