MAX_ITEMS = 10 # [[constant MAX_ITEMS]]

def compute_total(count) # [[function compute_total]]
  [count, MAX_ITEMS].min # [[reads MAX_ITEMS]]
end

class Base # [[class Base]]
  def describe # [[function Base.describe]]
    'base'
  end
end

class Cart < Base # [[class Cart; extends Base]]
  def self.create # [[function Cart.create]]
    Cart.new # [[calls Cart]]
  end

  def checkout # [[function Cart.checkout]]
    self.validate(true) # [[calls Cart.validate]]
    self.describe # [[calls Base.describe]]
  end

  def validate(strict) # [[function Cart.validate]]
    strict
  end
end
