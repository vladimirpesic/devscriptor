class Told # [[class Told]]
  def sort(it) # [[function Told.sort]]
    if it.is_a?(Cart) && it.validate(true) # [[calls Cart.validate]]
      it.validate(true) # [[calls Cart.validate]]
    end
    case it
    when Order then it.validate(true) # [[calls Order.validate]]
    when Cart
      it.validate(true) # [[calls Cart.validate]]
    end
  end
end
