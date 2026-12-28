require_relative 'stock'

# Which definition a name is of: by the module it is in.
module Names
  class Slip # [[class Slip]]
    def size # [[function Slip.size]]
      1
    end
  end

  class Desk # [[class Desk]]
    def own # [[function Desk.own]]
      Slip.new.size # [[calls Slip@names; calls Slip.size@names]]
    end

    def taken # [[function Desk.taken]]
      Stock::Slip.new.size # [[calls Slip@stock; calls Slip.size@stock]]
    end
  end
end
