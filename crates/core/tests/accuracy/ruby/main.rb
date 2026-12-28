require 'json'
require_relative 'cart'

def parse(text) # [[function parse]]
  text
end

def run # [[function run]]
  compute_total(MAX_ITEMS) # [[calls compute_total; reads MAX_ITEMS]]
  basket = Cart.new # [[calls Cart]]
  basket.checkout # [[calls Cart.checkout]]
  Cart.create.validate(true) # [[calls Cart.create; calls Cart.validate]]
  names = [1, 2]
  names.clear
  names.map { |name| name.to_s }
       .reject { |name| name.empty? }
       .join(',')
  JSON.parse('1')
  parse('a') # [[calls parse]]
end
