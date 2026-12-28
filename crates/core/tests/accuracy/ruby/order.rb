class Order # [[class Order]]
  def checkout # [[function Order.checkout]]
    self.validate(false) # [[calls Order.validate]]
  end

  def validate(strict) # [[function Order.validate]]
    strict
  end

  def clear # [[function Order.clear]]
    nil
  end

  def join(other) # [[function Order.join]]
    other
  end
end
