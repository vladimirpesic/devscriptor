class Shelf # [[class Shelf]]
  attr_reader :last

  def initialize # [[function Shelf.initialize]]
    @current = Cart.new # [[calls Cart]]
    @waiting = [Order.new] # [[calls Order]]
    @last = Order.new # [[calls Order]]
  end

  def pick # [[function Shelf.pick]]
    @current
  end

  def sweep # [[function Shelf.sweep]]
    @current.validate(true) # [[calls Cart.validate]]
    @waiting[0].validate(true) # [[calls Order.validate]]
    @waiting.first.validate(true) # [[calls Order.validate]]
    @waiting.each { |each| each.validate(true) } # [[calls Order.validate]]
    picked = pick # [[calls Shelf.pick]]
    picked.validate(true) # [[calls Cart.validate]]
    pick.validate(true) # [[calls Shelf.pick; calls Cart.validate]]
    last.validate(true) # [[calls Order.validate]]
  end
end
